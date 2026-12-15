use super::*;
use crate::workspace::{
    labels::text as label,
    studio::{self, Icon},
};
use egui::containers::menu::{MenuButton, MenuConfig, SubMenuButton, is_in_menu};
use egui::{Align2, AtomExt as _, Pos2, Rect, Ui};
use texelith_core::OutputRef;

fn icon_atom(icon: Icon) -> egui::Atom<'static> {
    egui::Atom::paint(egui::Vec2::splat(theme::ICON), move |ui, args| {
        studio::paint_icon(ui, icon, args.rect.center(), theme::ICON, theme::TEXT);
    })
}

fn settings_menu() -> MenuConfig {
    MenuConfig::new().close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
}

// Each area owns just one pill. The canvas remains the hovered/dragged widget
// between them, while windows and popups keep their normal input priority.
fn pill(ui: &Ui, id: &str, pos: Pos2, pivot: Align2, content: impl FnOnce(&mut Ui)) -> Rect {
    let area = egui::Area::new(ui.scope_id().with(id))
        .order(ui.layer_id().order)
        .fixed_pos(pos)
        .pivot(pivot)
        .movable(false)
        .constrain(false)
        .default_size(egui::Vec2::ZERO);
    ui.ctx().set_sublayer(ui.layer_id(), area.layer());
    area.show(ui.ctx(), |ui| {
        if ui.is_sizing_pass() {
            // A new area is invisible and skips hit testing on its measurement pass.
            ui.ctx()
                .request_discard("size viewport pills before presentation");
        }
        ui.spacing_mut().item_spacing.x = theme::XS;
        ui.spacing_mut().button_padding.x = theme::XS;
        theme::pill_frame().show(ui, |ui| ui.horizontal(content));
    })
    .response
    .rect
}

impl Controls {
    pub(crate) fn viewport_controls(&mut self, ui: &mut Ui) {
        if self.workspace.interface_hidden {
            self.show_interface_pill(ui);
            return;
        }
        if self.active == DocumentFamily::Mix {
            self.mix_viewport_controls(ui);
            return;
        }
        let bounds = ui.available_rect_before_wrap().shrink(theme::XS);
        let three_d = self.session.view_state().mode == ViewMode::ThreeD;
        let tiny = bounds.width() < theme::XL * 14.;
        let pane_right = if three_d && self.preview.split_view && !tiny {
            bounds.center().x - theme::SM
        } else {
            bounds.right()
        };
        let fold_maps = tiny && bounds.height() < 160.;
        let top_environment = three_d && bounds.width() >= theme::XL * 15.;
        let env = top_environment.then(|| {
            pill(
                ui,
                "environment-top",
                bounds.right_top(),
                Align2::RIGHT_TOP,
                |ui| {
                    self.environment_controls(ui, three_d);
                },
            )
        });
        let seams = pill(
            ui,
            "seams",
            egui::pos2(
                pane_right,
                env.map_or(bounds.top(), |env| env.bottom() + theme::XS),
            ),
            Align2::RIGHT_TOP,
            |ui| {
                if tiny {
                    ui.menu_button(icon_atom(Icon::Seamless), |ui| {
                        ui.horizontal(|ui| self.seam_buttons(ui));
                    })
                    .response
                    .on_hover_text(label("seamless-tiling"));
                } else {
                    self.seam_buttons(ui);
                }
            },
        );
        self.workspace.layout.seams_pill = Some(seams);
        let right_controls = env.map_or(seams, |env| env.union(seams));
        let mut cursor = bounds.left_top();
        let next_row = egui::pos2(bounds.left(), right_controls.bottom() + theme::XS);
        let view_width = if tiny {
            2.
        } else if three_d {
            9.
        } else {
            5.
        };
        if right_controls.left() - cursor.x < theme::XL * view_width {
            cursor = next_row;
        }
        let view = pill(ui, "view", cursor, Align2::LEFT_TOP, |ui| {
            if tiny {
                ui.menu_button(icon_atom(Icon::View), |ui| {
                    ui.horizontal(|ui| self.viewport_header(ui));
                    self.view_mode_menu(ui);
                    ui.horizontal(|ui| {
                        self.workspace.layout.tile_counts = Some(self.tile_counts(ui));
                    });
                    if fold_maps && self.workspace.maps_open.unwrap_or(true) {
                        let snapshot = self.session.snapshot();
                        self.map_choices(ui, snapshot.as_ref(), true);
                    }
                })
                .response
                .on_hover_text(label("view"));
            } else {
                self.viewport_header(ui);
                if three_d {
                    self.view_mode_menu(ui);
                }
            }
        });
        self.workspace.layout.viewport_toolbar = Some(view);
        cursor = view.right_top() + egui::vec2(theme::XS, 0.);
        if !tiny {
            if cursor.y < right_controls.bottom()
                && cursor.x + theme::XL * 6. > right_controls.left()
            {
                cursor = next_row;
            }
            let tiles = pill(ui, "tiling", cursor, Align2::LEFT_TOP, |ui| {
                ui.label(label("tiling"));
                self.workspace.layout.tile_counts = Some(self.tile_counts(ui));
            });
            self.workspace.layout.tiling_pill = Some(tiles);
            cursor = tiles.right_top() + egui::vec2(theme::XS, 0.);
        }
        if !fold_maps && self.workspace.maps_open.unwrap_or(true) {
            let snapshot = self.session.snapshot();
            let selected = snapshot.as_ref().map(|s| s.graph.selected_output_ref());
            let mask = snapshot.as_ref().and_then(|s| {
                s.graph
                    .layer_mask_output(self.session.view_state().selected_layer?)
            });
            let dropdown = bounds.width() < theme::XL * 34.;
            let map_width = if dropdown {
                theme::XL * 4.
            } else {
                egui::AreaState::load(ui.ctx(), ui.scope_id().with("map-strip"))
                    .and_then(|state| state.size)
                    .map_or(theme::XL * 16., |size| size.x + theme::XS)
            };
            let row_end = if cursor.y < right_controls.bottom() {
                right_controls.left()
            } else {
                bounds.right()
            };
            if cursor.x + map_width > row_end {
                cursor = egui::pos2(
                    bounds.left(),
                    (cursor.y + view.height() + theme::XS).max(right_controls.bottom() + theme::XS),
                );
            }
            let id = if dropdown { "map-menu" } else { "map-strip" };
            let maps = pill(ui, id, cursor, Align2::LEFT_TOP, |ui| {
                if dropdown {
                    let name = selected.map_or_else(
                        || label("maps"),
                        |output| {
                            if Some(output) == mask {
                                text("mask-view")
                            } else {
                                crate::material_ui::labels::text(crate::material_ui::map_label(
                                    output.port.map_kind(),
                                ))
                            }
                        },
                    );
                    let menu = ui.menu_button((name, icon_atom(Icon::Chevron)), |ui| {
                        self.map_choices(ui, snapshot.as_ref(), true);
                        if let Some(output) = mask
                            && self.mask_view_choice(ui, output, selected == mask)
                        {
                            ui.close();
                        }
                    });
                    self.workspace.layout.maps_toggle = Some(menu.response.rect);
                } else {
                    self.map_choices(ui, snapshot.as_ref(), false);
                    if let Some(output) = mask {
                        self.mask_view_choice(ui, output, selected == mask);
                    }
                }
            });
            self.workspace.layout.maps = Some(maps);
        }
        let compact_bottom = bounds.width() < theme::XL * 21.;
        let zoom = pill(
            ui,
            "zoom",
            bounds.left_bottom(),
            Align2::LEFT_BOTTOM,
            |ui| {
                if compact_bottom {
                    let trigger = ui.menu_button(format!("{:.0}%", self.preview.zoom), |ui| {
                        self.zoom_controls(ui, three_d)
                    });
                    trigger.response.on_hover_text(label("zoom"));
                } else {
                    self.zoom_controls(ui, three_d);
                }
            },
        );
        self.workspace.layout.view_bar = Some(zoom);
        if self.validate {
            let legend = pill(
                ui,
                "validate-legend",
                zoom.left_top() - egui::vec2(0., theme::XS),
                Align2::LEFT_BOTTOM,
                |ui| self.validation_legend(ui),
            );
            self.workspace
                .layout
                .viewport_buttons
                .insert("validate-legend", legend);
        }
        let env = env.unwrap_or_else(|| {
            pill(
                ui,
                "environment",
                bounds.right_bottom(),
                Align2::RIGHT_BOTTOM,
                |ui| {
                    if compact_bottom && three_d {
                        MenuButton::new(icon_atom(Icon::Light))
                            .config(settings_menu())
                            .ui(ui, |ui| self.environment_controls(ui, three_d))
                            .0
                            .on_hover_text(text("environment"));
                    } else {
                        self.environment_controls(ui, three_d);
                    }
                },
            )
        });
        self.workspace.layout.environment_pill = Some(env);
        if three_d {
            let (pos, pivot) = if top_environment {
                (bounds.right_bottom(), Align2::RIGHT_BOTTOM)
            } else if compact_bottom {
                (
                    env.left_top() - egui::vec2(0., theme::XS),
                    Align2::LEFT_BOTTOM,
                )
            } else {
                (
                    env.left_bottom() - egui::vec2(theme::XS, 0.),
                    Align2::RIGHT_BOTTOM,
                )
            };
            let mesh = pill(ui, "mesh", pos, pivot, |ui| self.mesh_controls(ui));
            self.workspace
                .layout
                .viewport_buttons
                .insert("mesh-pill", mesh);
            if let Some(error) = &self.preview.mesh_error {
                pill(
                    ui,
                    "mesh-error",
                    egui::pos2(mesh.right(), mesh.top() - theme::XS),
                    Align2::RIGHT_BOTTOM,
                    |ui| {
                        ui.set_max_width((bounds.width() - 2. * theme::SM).clamp(1., 320.));
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(error).color(ui.visuals().error_fg_color),
                            )
                            .wrap(),
                        );
                    },
                );
            }
        }
    }

    fn mix_viewport_controls(&mut self, ui: &mut Ui) {
        self.library_canvas_drop(ui);
        let bounds = ui.available_rect_before_wrap().shrink(theme::LG);
        let empty = self.empty_mix();
        if empty {
            self.mix_start_card(ui);
        } else {
            let view = pill(
                ui,
                "mix-view-mode",
                bounds.left_top(),
                Align2::LEFT_TOP,
                |ui| {
                    self.viewport_header(ui);
                    self.view_mode_menu(ui);
                },
            );
            self.workspace.layout.viewport_toolbar = Some(view);
            self.mix_tool_strip(ui, view.left_bottom() + egui::vec2(0., theme::MD));
            if self.mix_needs_material() {
                pill(
                    ui,
                    "mix-add-material",
                    bounds.center_bottom(),
                    Align2::CENTER_BOTTOM,
                    |ui| {
                        ui.weak(label("mix-add-material"));
                    },
                );
            }
            let three_d = self.session.view_state().mode == ViewMode::ThreeD;
            let settings_pos = if bounds.width() < theme::XL * 22. {
                egui::pos2(bounds.right(), view.bottom() + theme::XS)
            } else {
                bounds.right_top()
            };
            let settings = pill(
                ui,
                "mix-view-settings",
                settings_pos,
                Align2::RIGHT_TOP,
                |ui| {
                    self.environment_controls(ui, three_d);
                    MenuButton::new(icon_atom(Icon::View))
                        .config(settings_menu())
                        .ui(ui, |ui| {
                            self.zoom_controls(ui, three_d);
                            ui.horizontal(|ui| {
                                ui.label(label("tiling"));
                                self.tile_counts(ui);
                            });
                            if self.workspace.maps_open.unwrap_or(true) {
                                let snapshot = self.session.snapshot();
                                self.map_choices(ui, snapshot.as_ref(), true);
                            }
                        })
                        .0
                        .on_hover_text(label("view"));
                },
            );
            if self.workspace.maps_open.unwrap_or(true)
                && let Some(snapshot) = self.session.snapshot()
                && let Some(node) = self.session.view_state().selected_layer
                && !self.is_mix_base(node)
                && let Some(output) = snapshot.graph.layer_mask_output(node)
            {
                pill(
                    ui,
                    "mix-mask-view",
                    settings.left_top() - egui::vec2(theme::XS, 0.),
                    Align2::RIGHT_TOP,
                    |ui| {
                        self.mask_view_choice(
                            ui,
                            output,
                            snapshot.graph.selected_output_ref() == output,
                        );
                    },
                );
            }
        }
        let preview = pill(
            ui,
            "mix-preview",
            bounds.right_bottom(),
            Align2::RIGHT_BOTTOM,
            |ui| {
                self.mix_preview_picker(ui, (bounds.width() - 54.).clamp(76., 228.));
            },
        );
        if self.model_preview_active() {
            let status_above = bounds.width() < 620.;
            let pos = if status_above {
                preview.right_top() - egui::vec2(0., theme::XS)
            } else {
                preview.left_bottom() - egui::vec2(theme::SM, 0.)
            };
            pill(ui, "mix-model-status", pos, Align2::RIGHT_BOTTOM, |ui| {
                self.model_status(ui, status_above);
            });
            self.model_dialogs(ui);
        }
    }

    fn mix_preview_picker(&mut self, ui: &mut Ui, label_width: f32) {
        let shape = self.mix_preview_mesh().clone();
        let model = self
            .projects
            .model
            .as_ref()
            .and_then(|model| model.path().file_name())
            .map(|name| name.to_string_lossy().into_owned())
            .or_else(|| {
                self.session
                    .model_binding()
                    .map(|binding| binding.mesh.relative_path.clone())
            });
        let primitives = [
            (PreviewMesh::Plane, "plane"),
            (PreviewMesh::Sphere, "sphere"),
            (PreviewMesh::Cube, "cube"),
            (PreviewMesh::Cylinder, "cylinder"),
        ];
        let current = primitives
            .iter()
            .find(|(mesh, _)| *mesh == shape)
            .map(|(_, key)| text(key))
            .or_else(|| model.clone())
            .or_else(|| {
                BUILTIN_MESHES
                    .iter()
                    .find(|(mesh, _)| *mesh == shape)
                    .map(|(_, key)| text(key))
            })
            .unwrap_or_else(|| text("custom"));
        let mut args = fluent_bundle::FluentArgs::new();
        args.set("shape", current);
        let title = crate::workspace::labels::format("preview-shape-value", Some(&args));
        let font = egui::TextStyle::Button.resolve(ui.style());
        let width = ui
            .painter()
            .layout_no_wrap(title.clone(), font, theme::TEXT)
            .size()
            .x
            .max(108.)
            .min(label_width);
        let slot = egui::vec2(width, ui.text_style_height(&egui::TextStyle::Button));
        let caption = title
            .as_str()
            .atom_size(slot)
            .atom_max_size(slot)
            .atom_align(Align2::LEFT_CENTER);
        let button = ui
            .add(egui::Button::new((caption, icon_atom(Icon::Chevron))))
            .on_hover_text(&title);
        self.workspace.layout.preview_shape = Some(button.rect);
        let popup_id = egui::Id::unique("mix-preview-popup");
        if self.workspace.preview_menu_requested {
            egui::Popup::open_id(ui.ctx(), popup_id);
            self.workspace.preview_menu_requested = false;
        }
        egui::Popup::menu(&button)
            .id(popup_id)
            .align(egui::RectAlign::TOP_END)
            .show(|ui| {
                ui.set_min_width(158.);
                for (primitive, key) in primitives {
                    if ui
                        .add_enabled(
                            self.session.has_document(),
                            egui::Button::selectable(shape == primitive, text(key)),
                        )
                        .clicked()
                    {
                        self.set_mix_preview_shape(Some(primitive));
                        ui.close();
                        return;
                    }
                }
                ui.separator();
                if let Some(model) = model {
                    let loaded = self.workspace.mix.model.preview_shape.is_none();
                    let name = if loaded {
                        format!("✓ {model}")
                    } else {
                        model
                    };
                    if ui.selectable_label(loaded, name).clicked() {
                        self.set_mix_preview_shape(None);
                        ui.close();
                    }
                }
                if ui.button(label("workspace-model-open")).clicked() {
                    self.browse_preview_asset(true);
                    ui.close();
                }
            });
    }

    fn mask_view_choice(&mut self, ui: &mut Ui, output: OutputRef, selected: bool) -> bool {
        let response = theme::segment(ui, selected, text("mask-view"));
        #[cfg(test)]
        {
            self.workspace.layout.mask_view = Some(response.rect);
        }
        let clicked = response.clicked();
        if clicked {
            self.select_mask_view(output);
        }
        clicked
    }

    fn seam_buttons(&mut self, ui: &mut Ui) {
        self.seamless_actions(ui, false);
        let button = studio::small_button(
            ui,
            Icon::Heatmap,
            &crate::material_ui::labels::text("Seam heatmap"),
            self.heatmap,
        )
        .on_hover_text(label("heatmap-help"));
        self.workspace.layout.heatmap = Some(button.rect);
        self.handle_heatmap(&button);
        let validate = theme::segment(ui, self.validate, label("validate"))
            .on_hover_text(label("validate-tip"));
        self.workspace
            .layout
            .viewport_buttons
            .insert("validate", validate.rect);
        if validate.clicked() {
            self.validate = !self.validate;
            ui.ctx().request_repaint();
        }
    }

    /// Legend of the PBR validator: the three marks and the share of albedo
    /// pixels outside the range.
    fn validation_legend(&mut self, ui: &mut Ui) {
        use texelith_gpu::pbr::albedo_range::*;
        let current = self.session.snapshot().map(|s| s.generation);
        let stats = self
            .validation
            .filter(|v| Some(v.generation) == current)
            .map(|v| v.stats);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 2.;
            let percent = |count: fn(&AlbedoRangeStats) -> u64| {
                stats.map_or_else(
                    || "…".to_owned(),
                    |s| format!("{:.1}%", s.percent(count(&s))),
                )
            };
            for (mark, key, count) in [
                (
                    MARK_TOO_DARK,
                    "validate-too-dark",
                    (|s: &AlbedoRangeStats| s.too_dark) as fn(&AlbedoRangeStats) -> u64,
                ),
                (MARK_TOO_BRIGHT, "validate-too-bright", |s| s.too_bright),
                (MARK_METAL_TOO_DARK, "validate-metal-dark", |s| {
                    s.metal_too_dark
                }),
            ] {
                ui.horizontal(|ui| {
                    let (rect, _) =
                        ui.allocate_exact_size(egui::vec2(10., 10.), egui::Sense::hover());
                    ui.painter().rect_filled(
                        rect,
                        2.,
                        egui::Color32::from_rgb(mark[0], mark[1], mark[2]),
                    );
                    ui.small(format!("{} {}", label(key), percent(count)));
                });
            }
            ui.add(
                egui::Label::new(
                    egui::RichText::new(format!(
                        "{} {}",
                        label("validate-out-of-range"),
                        percent(AlbedoRangeStats::out_of_range)
                    ))
                    .small(),
                )
                .extend(),
            )
            .on_hover_text(label("validate-legend-tip"));
        });
    }

    fn zoom_controls(&mut self, ui: &mut Ui, three_d: bool) {
        let mut old_zoom = self.preview.zoom;
        for (icon, key) in [
            (Icon::Pan, "pan"),
            (Icon::Fit, "fit"),
            (Icon::ZoomIn, "zoom-in"),
            (Icon::ZoomOut, "zoom-out"),
        ] {
            let button = studio::small_button(
                ui,
                icon,
                &label(key),
                matches!(icon, Icon::Pan) && self.active_paint_tool().is_none(),
            );
            self.workspace
                .layout
                .viewport_buttons
                .insert(key, button.rect);
            if button.clicked() {
                match icon {
                    Icon::Pan => self.set_brush_enabled(false),
                    Icon::Fit => {
                        self.fit_view();
                        old_zoom = self.preview.zoom;
                    }
                    Icon::ZoomIn => self.preview.zoom = (self.preview.zoom * 1.25).min(400.),
                    Icon::ZoomOut => self.preview.zoom = (self.preview.zoom / 1.25).max(25.),
                    _ => unreachable!(),
                }
            }
        }
        let menu = ui.menu_button(
            (
                format!("{:.0}%", self.preview.zoom),
                icon_atom(Icon::Chevron),
            ),
            |ui| {
                for zoom in [25., 50., 75., 100., 150., 200., 400.] {
                    if ui
                        .selectable_value(&mut self.preview.zoom, zoom, format!("{zoom:.0}%"))
                        .clicked()
                    {
                        ui.close();
                    }
                }
            },
        );
        self.workspace
            .layout
            .viewport_buttons
            .insert("zoom", menu.response.rect);
        if old_zoom != self.preview.zoom && three_d && !self.preview.split_view {
            let mut camera = self.session.view_state().camera;
            camera.distance = (camera.distance * old_zoom / self.preview.zoom).clamp(0.3, 20.);
            self.action(UiAction::Request(CommandRequest::SetCamera { camera }));
        }
        if three_d {
            let menu = ui.menu_button(icon_atom(Icon::Orbit), |ui| {
                if ui.button(text("reset-camera")).clicked() {
                    self.reset_viewport_camera();
                }
                ui.checkbox(&mut self.preview.turntable, text("turntable"));
                ui.label(label("move-view"));
                let mut camera = self.session.view_state().camera;
                let mut changed = false;
                for (axis, value) in ["X", "Y", "Z"].into_iter().zip(&mut camera.target) {
                    changed |= ui
                        .add(egui::DragValue::new(value).speed(0.01).prefix(axis))
                        .changed();
                }
                if changed {
                    self.action(UiAction::Request(CommandRequest::SetCamera { camera }));
                }
            });
            self.workspace
                .layout
                .viewport_buttons
                .insert("orbit", menu.response.rect);
            menu.response.on_hover_text(text("orbit"));
        }
    }

    fn environment_controls(&mut self, ui: &mut Ui, three_d: bool) {
        if three_d {
            use crate::compare::display_settings::{PRESETS, preset_label};
            let name = if self.preview.hdr_path.is_empty() {
                text(preset_label(self.preview.environment_preset))
            } else {
                std::path::Path::new(&self.preview.hdr_path)
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned()
            };
            let slot = egui::vec2(
                theme::ENVIRONMENT_NAME_WIDTH,
                ui.text_style_height(&egui::TextStyle::Button),
            );
            let title = name
                .as_str()
                .atom_size(slot)
                .atom_max_size(slot)
                .atom_align(Align2::LEFT_CENTER);
            let menu = ui.menu_button((title, icon_atom(Icon::Chevron)), |ui| {
                ui.strong(text("environment-presets"));
                for preset in PRESETS {
                    let studio = preset == Default::default();
                    let choice = ui.selectable_label(
                        self.preview.hdr_path.is_empty()
                            && self.preview.environment_preset == preset,
                        text(preset_label(preset)),
                    );
                    self.workspace.layout.viewport_buttons.insert(
                        if studio {
                            "procedural-sky"
                        } else {
                            preset_label(preset)
                        },
                        choice.rect,
                    );
                    if choice.clicked() {
                        self.preview.pending = Some(if studio {
                            Load::Sky
                        } else {
                            Load::Preset(preset)
                        });
                        self.preview.environment_preset = preset;
                        self.preview.hdr_path.clear();
                        ui.close();
                    }
                }
                ui.separator();
                if ui.button(text("load-hdr")).clicked() {
                    self.browse_preview_asset(false);
                    ui.close();
                }
            });
            self.workspace
                .layout
                .viewport_buttons
                .insert("sky", menu.response.rect);
            #[cfg(feature = "harness")]
            self.workspace
                .layout
                .viewport_popups
                .insert("sky", egui::Popup::default_response_id(&menu.response));
            menu.response.on_hover_text(name);
            let config = settings_menu();
            let display = |ui: &mut Ui| self.display_panel(ui);
            let (light, _) = if is_in_menu(ui) {
                SubMenuButton::new(icon_atom(Icon::Settings))
                    .config(config)
                    .ui(ui, display)
            } else {
                MenuButton::new(icon_atom(Icon::Settings))
                    .config(config)
                    .ui(ui, display)
            };
            self.workspace
                .layout
                .viewport_buttons
                .insert("light", light.rect);
            #[cfg(feature = "harness")]
            self.workspace
                .layout
                .viewport_popups
                .insert("light", egui::Popup::default_response_id(&light));
            light.on_hover_text(text("display"));
        }
        self.viewport_compare(ui);
    }

    fn mesh_controls(&mut self, ui: &mut Ui) {
        let current = self.session.view_state().mesh.clone();
        let name = BUILTIN_MESHES
            .iter()
            .find(|(mesh, _)| *mesh == current)
            .map(|(_, key)| text(key))
            .unwrap_or_else(|| {
                if self.preview.imported_mesh_name.is_empty() {
                    text("custom")
                } else {
                    self.preview.imported_mesh_name.clone()
                }
            });
        let slot = egui::vec2(
            theme::ENVIRONMENT_NAME_WIDTH,
            ui.text_style_height(&egui::TextStyle::Button),
        );
        let title = name
            .as_str()
            .atom_size(slot)
            .atom_max_size(slot)
            .atom_align(Align2::LEFT_CENTER);
        let menu = ui.menu_button((title, icon_atom(Icon::Chevron)), |ui| {
            for (mesh, key) in BUILTIN_MESHES {
                let response = ui.selectable_label(mesh == current, text(key));
                self.workspace
                    .layout
                    .viewport_buttons
                    .insert(key, response.rect);
                if response.clicked() {
                    self.select_preview_mesh(mesh);
                    ui.close();
                }
            }
            if let Some(mesh) = self.preview.imported_mesh.clone()
                && ui
                    .selectable_label(mesh == current, &self.preview.imported_mesh_name)
                    .clicked()
            {
                self.select_preview_mesh(mesh);
                ui.close();
            }
            ui.separator();
            let load = ui.button(text("load-model"));
            self.workspace
                .layout
                .viewport_buttons
                .insert("load-model", load.rect);
            if load.clicked() {
                self.browse_preview_asset(true);
                ui.close();
            }
        });
        self.workspace
            .layout
            .viewport_buttons
            .insert("mesh", menu.response.rect);
        menu.response.on_hover_text(name);
    }
}
