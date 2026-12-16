use super::*;
use crate::compare::assets::Load;
use crate::compare::labels::text;
use crate::theme;
use texelith_core::{DisplacementQuality, PreviewMesh, ViewMode};

#[path = "overlay.rs"]
mod overlay;

const BUILTIN_MESHES: [(PreviewMesh, &str); 6] = [
    (PreviewMesh::PreviewBall, "preview-ball"),
    (PreviewMesh::RoundedCube, "rounded-cube"),
    (PreviewMesh::Plane, "plane"),
    (PreviewMesh::Cube, "cube"),
    (PreviewMesh::Sphere, "sphere"),
    (PreviewMesh::Cylinder, "cylinder"),
];

/// The display name of a built-in preview shape, or "Custom mesh".
pub(crate) fn builtin_mesh_label(mesh: &PreviewMesh) -> String {
    BUILTIN_MESHES
        .iter()
        .find(|(candidate, _)| candidate == mesh)
        .map_or_else(|| text("custom"), |(_, key)| text(key))
}

impl Controls {
    pub(crate) fn mesh_loaded(&mut self, locator: texelith_core::OpaqueLocator, name: String) {
        if self.preview.mesh_hint == crate::compare::MeshHint::Unseen
            && self.session.has_document()
            && self.session.material_intent() == texelith_core::MaterialIntent::Tileable
        {
            self.preview.mesh_hint = crate::compare::MeshHint::Visible;
        }
        let mesh = PreviewMesh::Custom(locator);
        self.preview.imported_mesh_name = name;
        self.preview.imported_mesh = Some(mesh.clone());
        if self.session.has_document() {
            self.action(UiAction::Request(CommandRequest::SetMesh { mesh }));
        }
    }

    pub(crate) fn viewport_header(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 1.;
            let enabled = self.session.has_document();
            let r = theme::RADIUS;
            for (index, (mode, title, split, corners)) in [
                (
                    ViewMode::TwoD,
                    "2D".into(),
                    false,
                    egui::CornerRadius {
                        nw: r,
                        sw: r,
                        ne: 0,
                        se: 0,
                    },
                ),
                (
                    ViewMode::ThreeD,
                    "3D".into(),
                    false,
                    egui::CornerRadius::ZERO,
                ),
                (
                    ViewMode::ThreeD,
                    crate::workspace::labels::text("split"),
                    true,
                    egui::CornerRadius {
                        nw: 0,
                        sw: 0,
                        ne: r,
                        se: r,
                    },
                ),
            ]
            .into_iter()
            .enumerate()
            {
                let selected = self.session.view_state().mode == mode
                    && (mode == ViewMode::TwoD || self.preview.split_view == split);
                let title = egui::RichText::new(title).color(if selected {
                    theme::ON_ACCENT
                } else {
                    theme::TEXT
                });
                let response = ui.add_enabled(
                    enabled,
                    egui::Button::selectable(selected, title)
                        .corner_radius(corners)
                        .frame_when_inactive(true)
                        .fill(if selected {
                            theme::ACCENT
                        } else {
                            theme::RAISED
                        }),
                );
                self.workspace.layout.mode_buttons[index] = Some(response.rect);
                if response.clicked() {
                    self.preview.split_view = split;
                    if split && self.viewing_bound_model() {
                        self.set_paint_tool(None);
                    }
                    self.preview.revision += 1;
                    self.action(UiAction::Request(CommandRequest::SetMode { mode }));
                }
            }
        });
    }

    pub(crate) fn tile_counts(&mut self, ui: &mut egui::Ui) -> [egui::Rect; 3] {
        let mut buttons = [egui::Rect::NOTHING; 3];
        let mut tiles = self.session.view_state().tiles;
        let uv = self.session.material_intent() == texelith_core::MaterialIntent::UvTexture;
        for count in 1..=3 {
            let button = ui
                .add_enabled_ui(!uv, |ui| {
                    theme::segment(ui, tiles.count == count, format!("{count}×"))
                })
                .inner
                .on_disabled_hover_text(crate::input_locale::labels::text("uv-tiling"));
            buttons[count as usize - 1] = button.rect;
            if button.clicked() {
                tiles.count = count;
            }
        }
        if tiles != self.session.view_state().tiles {
            self.action(UiAction::Request(CommandRequest::SetTiles { tiles }));
        }
        buttons
    }

    pub(crate) fn seamless_actions(&mut self, ui: &mut egui::Ui, explanations: bool) {
        use crate::workspace::labels::text as label;
        use crate::workspace::studio::{self, Icon};
        for (index, (key, icon, method)) in [
            (
                "make-seamless",
                Icon::Seamless,
                texelith_core::SeamlessMethod::OffsetBlend { overlap: 0.25 },
            ),
            (
                "fix-seams",
                Icon::FixSeams,
                texelith_core::SeamlessMethod::Histogram {
                    base: texelith_core::SeamlessBase::OffsetBlend { overlap: 0.25 },
                    strength: 1.,
                },
            ),
            (
                "match-edges",
                Icon::MatchEdges,
                texelith_core::SeamlessMethod::Splat {
                    seed: 0,
                    grid: 4,
                    overlap: 0.25,
                },
            ),
        ]
        .into_iter()
        .enumerate()
        {
            if explanations && index == 0 {
                ui.small(label("make-seamless-help"));
                continue;
            }
            let enabled = self.session.snapshot().is_some()
                && self.session.material_intent() == texelith_core::MaterialIntent::Tileable;
            let response = if explanations {
                ui.add_enabled(enabled, egui::Button::new(label(key)))
            } else {
                let button = ui
                    .add_enabled_ui(enabled, |ui| {
                        studio::small_button(ui, icon, &label(key), false)
                    })
                    .inner;
                self.workspace.layout.seamless[index] = Some(button.rect);
                button
            };
            if response
                .on_disabled_hover_text(crate::input_locale::labels::text("uv-pixels"))
                .clicked()
            {
                self.studio_seamless(method);
            }
            if explanations {
                ui.small(label(&format!("{key}-help")));
            }
        }
    }

    fn handle_heatmap(&mut self, response: &egui::Response) {
        if response.clicked() {
            self.action(UiAction::Request(CommandRequest::InspectSeams {
                enabled: !self.heatmap,
            }));
        }
    }

    fn studio_seamless(&mut self, method: texelith_core::SeamlessMethod) {
        if let Some(snapshot) = self.session.snapshot() {
            let (_, painted_mask) = crate::material_ui::options(&snapshot.graph);
            self.action(UiAction::Request(CommandRequest::ConfigureMaterial {
                seamless: true,
                painted_mask,
            }));
        }
        if let Some(snapshot) = self.session.snapshot() {
            let nodes: Vec<_> = snapshot
                .graph
                .material_nodes()
                .iter()
                .filter(|n| matches!(n.params, texelith_core::MaterialNodeParams::Seamless { .. }))
                .map(|n| n.id)
                .collect();
            for node in nodes {
                self.action(UiAction::Request(CommandRequest::SetParameter {
                    gesture: None,
                    address: texelith_core::ParameterAddress {
                        node,
                        parameter: texelith_core::ParameterId::SeamlessMethod,
                    },
                    value: texelith_core::ParameterValue::SeamlessMethod(method.clone()),
                }));
            }
        }
    }
    fn viewport_compare(&mut self, ui: &mut egui::Ui) {
        let compare = ui.menu_button("A / B", |ui| {
            let button = ui.button(text("capture-a"));
            self.workspace
                .layout
                .viewport_buttons
                .insert("capture-a", button.rect);
            if button.clicked() {
                self.action(UiAction::Request(CommandRequest::CaptureA {}));
            }
            let button = ui.button(text("capture-b"));
            self.workspace
                .layout
                .viewport_buttons
                .insert("capture-b", button.rect);
            if button.clicked() {
                self.action(UiAction::Request(CommandRequest::CaptureB {}));
            }
            ui.add_enabled_ui(self.session.view_state().capture_a.is_some(), |ui| {
                if ui
                    .checkbox(&mut self.preview.compare_enabled, text("compare"))
                    .changed()
                {
                    self.preview.split_view = false;
                    self.preview.revision += 1;
                }
            });
            let mut fraction = self.session.view_state().split_fraction;
            if theme::slider(ui, egui::Slider::new(&mut fraction, 0.0..=1.0)).changed() {
                self.action(UiAction::Request(CommandRequest::SetSplit { fraction }));
            }
        });
        self.workspace.layout.compare = Some(compare.response.rect);
        compare.response.on_hover_text(text("compare"));
    }
    fn fit_view(&mut self) {
        self.preview.zoom = 100.;
        self.preview.pan = egui::Vec2::ZERO;
        if self.session.view_state().mode == ViewMode::ThreeD {
            self.reset_viewport_camera();
        }
    }
    pub(crate) fn preview_mesh_choices(&mut self, ui: &mut egui::Ui) {
        let current = self.session.view_state().mesh.clone();
        for (mesh, label) in BUILTIN_MESHES {
            if ui.selectable_label(current == mesh, text(label)).clicked() {
                self.select_preview_mesh(mesh);
                ui.close();
            }
        }
        if let Some(imported) = self.preview.imported_mesh.clone()
            && ui
                .selectable_label(current == imported, text("custom"))
                .clicked()
        {
            self.select_preview_mesh(imported);
            ui.close();
        }
        if self.active == DocumentFamily::Mix
            && ui
                .button(crate::workspace::labels::text("workspace-model-open"))
                .clicked()
        {
            self.browse_preview_asset(true);
            ui.close();
        }
    }

    pub(crate) fn viewport_settings(&mut self, ui: &mut egui::Ui) {
        if self.session.snapshot().is_none() {
            return;
        }
        let view = self.session.view_state().clone();
        let material = self.active == DocumentFamily::Material;
        if view.mode == ViewMode::ThreeD {
            if material {
                egui::ComboBox::from_id_salt("preview-mesh")
                    .selected_text(text(match view.mesh {
                        PreviewMesh::PreviewBall => "preview-ball",
                        PreviewMesh::RoundedCube => "rounded-cube",
                        PreviewMesh::Plane => "plane",
                        PreviewMesh::Cube => "cube",
                        PreviewMesh::Sphere => "sphere",
                        PreviewMesh::Cylinder => "cylinder",
                        _ => "custom",
                    }))
                    .show_ui(ui, |ui| self.preview_mesh_choices(ui));
            }
            self.surface_controls(ui);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().slider_width = 100.;
                ui.label(text("exposure"));
                if theme::slider(
                    ui,
                    egui::Slider::new(&mut self.preview.exposure, -5.0..=5.0),
                )
                .changed()
                {
                    self.preview.revision += 1;
                }
                if ui.button(text("reset-camera")).clicked() {
                    self.reset_viewport_camera();
                }
                ui.checkbox(&mut self.preview.timings, text("timings"));
                ui.checkbox(&mut self.preview.turntable, text("turntable"));
            });
        }
        ui.horizontal_wrapped(|ui| {
            let mut tiles = view.tiles;
            ui.add_enabled(
                self.session.material_intent() == texelith_core::MaterialIntent::Tileable,
                egui::Checkbox::new(&mut tiles.random_rotation, text("rotation")),
            )
            .on_disabled_hover_text(crate::input_locale::labels::text("uv-tiling"))
            .on_hover_text(text("rotation-warning"));
            if tiles.random_rotation {
                ui.add(egui::DragValue::new(&mut tiles.seed));
            }
            if tiles != view.tiles {
                self.action(UiAction::Request(CommandRequest::SetTiles { tiles }));
            }
        });
        if view.mode == ViewMode::ThreeD {
            egui::CollapsingHeader::new(text("assets")).show(ui, |ui| {
                if material {
                    ui.horizontal_wrapped(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut self.preview.mesh_path)
                                .hint_text(text("mesh-path"))
                                .desired_width(220.),
                        );
                        if ui
                            .button(crate::input_locale::labels::text("native-browse"))
                            .clicked()
                        {
                            self.browse_preview_asset(true);
                        }
                        if ui.button(text("load-mesh")).clicked() {
                            self.request_intent(crate::input_locale::DropIntent::Mesh(
                                self.preview.mesh_path.clone().into(),
                            ));
                        }
                    });
                }
                if let Some(error) = &self.preview.mesh_error {
                    ui.colored_label(ui.visuals().error_fg_color, error);
                }
                ui.horizontal_wrapped(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.preview.hdr_path)
                            .hint_text(text("hdr-path"))
                            .desired_width(220.),
                    );
                    if ui
                        .button(crate::input_locale::labels::text("native-browse"))
                        .clicked()
                    {
                        self.browse_preview_asset(false);
                    }
                    if ui.button(text("load-hdr")).clicked() {
                        self.preview.pending =
                            Some(Load::Hdr(self.preview.hdr_path.clone().into()));
                    }
                });
            });
            egui::CollapsingHeader::new(text("environment")).show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.checkbox(&mut self.preview.environment_enabled, text("ibl-enabled"));
                    ui.checkbox(&mut self.preview.background_visible, text("sky-background"));
                    if ui.button(text("sky")).clicked() {
                        self.preview.pending = Some(Load::Sky);
                    }
                });
                let mut light = view.light.clone();
                let mut light_changed = false;
                egui::Grid::new("viewport-lighting").show(ui, |ui| {
                    let preview = &mut self.doc_mut().preview;
                    for (key, value, range) in [
                        (
                            "environment-rotation",
                            &mut preview.environment_rotation,
                            0.0..=360.0,
                        ),
                        (
                            "environment-intensity",
                            &mut preview.environment_intensity,
                            0.0..=8.0,
                        ),
                        ("background-blur", &mut preview.background_blur, 0.0..=1.0),
                    ] {
                        ui.label(text(key));
                        theme::slider(ui, egui::Slider::new(value, range));
                        ui.end_row();
                    }
                    ui.label(text("light"));
                    light_changed |=
                        theme::slider(ui, egui::Slider::new(&mut light.intensity, 0.0..=10.0))
                            .changed();
                    ui.end_row();
                    // Direction is the vector towards the light, in world space.
                    for (axis, value) in ["X", "Y", "Z"].into_iter().zip(&mut light.direction) {
                        ui.label(format!("{} {axis}", text("light-direction")));
                        light_changed |=
                            theme::slider(ui, egui::Slider::new(value, -1.0..=1.0)).changed();
                        ui.end_row();
                    }
                });
                if light_changed {
                    self.action(UiAction::Request(CommandRequest::SetLight { light }));
                }
                ui.small(text("orbit"));
            });
        }
    }

    pub(crate) fn surface_controls(&mut self, ui: &mut egui::Ui) {
        let mut displacement = self.session.view_state().displacement;
        let original = displacement;
        let toggle = ui.checkbox(&mut displacement.enabled, text("displacement"));
        self.workspace
            .layout
            .viewport_buttons
            .insert("displacement-toggle", toggle.rect);
        if displacement.enabled {
            ui.horizontal(|ui| {
                let label = ui.label(text("displacement-strength"));
                ui.spacing_mut().slider_width = 90.;
                let strength = theme::slider(
                    ui,
                    egui::Slider::new(&mut displacement.strength, 0.0..=0.5).fixed_decimals(2),
                )
                .labelled_by(label.id);
                self.workspace
                    .layout
                    .viewport_buttons
                    .insert("displacement-strength", strength.rect);
            });
            ui.horizontal(|ui| {
                use DisplacementQuality::*;
                let choices = [
                    (Low, "displacement-low"),
                    (Medium, "displacement-medium"),
                    (High, "displacement-high"),
                    (Ultra, "displacement-ultra"),
                ];
                let current = choices
                    .iter()
                    .find(|(quality, _)| *quality == displacement.quality)
                    .expect("all displacement qualities")
                    .1;
                ui.label(text("displacement-quality"));
                egui::ComboBox::from_id_salt("displacement-quality")
                    .selected_text(text(current))
                    .show_ui(ui, |ui| {
                        for (quality, label) in choices {
                            ui.selectable_value(&mut displacement.quality, quality, text(label));
                        }
                    });
            });
            ui.collapsing(text("displacement-more"), |ui| {
                ui.horizontal(|ui| {
                    let label = ui.label(text("displacement-midlevel"));
                    ui.spacing_mut().slider_width = 90.;
                    theme::slider(
                        ui,
                        egui::Slider::new(&mut displacement.midlevel, 0.0..=1.0).fixed_decimals(2),
                    )
                    .labelled_by(label.id);
                });
            });
        } else {
            ui.add_enabled_ui(
                self.session.material_intent() == texelith_core::MaterialIntent::Tileable,
                |ui| {
                    let mut pom = self.session.view_state().pom;
                    ui.horizontal(|ui| {
                        ui.checkbox(&mut pom.enabled, text("parallax"));
                        if pom.enabled {
                            ui.label(text("depth"));
                            ui.spacing_mut().slider_width = 90.;
                            theme::slider(ui, egui::Slider::new(&mut pom.scale, 0.0..=0.2));
                        }
                    });
                    if pom != self.session.view_state().pom {
                        self.action(UiAction::Request(CommandRequest::SetPom { pom }));
                    }
                },
            )
            .response
            .on_disabled_hover_text(crate::input_locale::labels::text("uv-pixels"));
        }
        if displacement != original {
            self.action(UiAction::Request(CommandRequest::SetDisplacement {
                displacement,
            }));
        }
    }
    pub(crate) fn orbit_viewport(
        &mut self,
        ui: &egui::Ui,
        response: &egui::Response,
        pick: impl FnMut([f32; 2]) -> Option<texelith_gpu::viewport_resources::DepthRead>,
    ) {
        if self.session.view_state().mode != ViewMode::ThreeD {
            return;
        }
        if response.clicked() || response.drag_started() {
            response.request_focus();
        }
        if (response.has_focus() || (response.hovered() && !ui.ctx().egui_wants_keyboard_input()))
            && ui.input(|i| i.key_pressed(egui::Key::F))
        {
            self.reset_viewport_camera();
            return;
        }
        let camera = self.session.view_state().camera;
        let fov = self.library.settings.viewport.vertical_fov();
        if let Some(camera) = self
            .preview
            .navigation
            .track(ui, response, camera, fov, pick)
        {
            self.preview.turntable = false;
            self.action(UiAction::Request(CommandRequest::SetCamera { camera }));
        }
        if self.preview.turntable && ui.input(|i| i.focused) {
            let seconds = ui.input(|i| i.stable_dt).clamp(0., 0.05);
            let mut camera = self.session.view_state().camera;
            camera.yaw = (camera.yaw + seconds * 0.15).rem_euclid(std::f32::consts::TAU);
            self.action(UiAction::Request(CommandRequest::SetCamera { camera }));
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(16));
        }
    }
    fn select_preview_mesh(&mut self, mesh: PreviewMesh) {
        self.action(UiAction::Request(CommandRequest::SetMesh { mesh }));
    }
    pub(crate) fn reset_viewport_camera(&mut self) {
        self.preview.navigation = Default::default();
        let camera = self.framed_camera();
        self.action(UiAction::Request(CommandRequest::SetCamera { camera }));
    }

    /// The camera that shows the whole preview shape in the viewport. The
    /// Plane is framed at the project's plane size and the document's aspect.
    pub(crate) fn framed_camera(&self) -> texelith_core::Camera {
        let mesh = self.mix_preview_mesh();
        let fov = self.library.settings.viewport.vertical_fov();
        if *mesh != PreviewMesh::Plane {
            return crate::compare::frame_camera_with_fov(mesh, self.preview.aspect, fov);
        }
        let [width, depth] = texelith_core::PreviewSetup::aspect_axes(self.plane_document_extent());
        let mut camera =
            crate::compare::frame_camera_scaled(mesh, self.preview.aspect, fov, [width, 1., depth]);
        camera.distance *= self.session.view_state().setup.plane_scale();
        camera
    }

    /// The document extent the 3D Plane takes its aspect from: the selected
    /// output, as in the 2D view. Without a document the Plane is square.
    pub(crate) fn plane_document_extent(&self) -> texelith_core::Extent {
        self.session
            .snapshot()
            .and_then(|snapshot| {
                snapshot
                    .graph
                    .material_output_extent(snapshot.graph.selected_output_ref())
                    .ok()
            })
            .unwrap_or(texelith_core::Extent::square(1))
    }

    /// F frames the 3D viewport while the pointer is over it, ahead of the
    /// Fill tool's shortcut.
    pub(crate) fn f_frames_viewport(&self, ctx: &egui::Context) -> bool {
        self.session.view_state().mode == ViewMode::ThreeD
            && self.session.has_document()
            && !self.start_screen
            && self
                .workspace
                .layout
                .center
                .zip(ctx.pointer_hover_pos())
                .is_some_and(|(center, pointer)| center.contains(pointer))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(c: &mut Controls, ctx: &egui::Context, events: Vec<egui::Event>, focus: bool) {
        let mut output = ctx.run_ui(
            egui::RawInput {
                focused: true,
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(500., 400.),
                )),
                events,
                ..Default::default()
            },
            |ui| {
                let (_, response) =
                    ui.allocate_exact_size(egui::vec2(400., 300.), egui::Sense::click_and_drag());
                if focus {
                    response.request_focus();
                }
                c.orbit_viewport(ui, &response, |_| None);
            },
        );
        output.textures_delta.clear();
    }
    fn controls() -> Controls {
        let mut c = Controls::new(true);
        c.action(UiAction::Request(CommandRequest::SetMode {
            mode: ViewMode::ThreeD,
        }));
        c
    }
    #[test]
    fn displacement_toggle_and_strength_dispatch_view_changes() {
        let mut c = controls();
        assert!(c.session.view_state().displacement.enabled);
        c.action(UiAction::Request(CommandRequest::SetDisplacement {
            displacement: texelith_core::Displacement::default(),
        }));
        let original = c.session().snapshot().unwrap();
        let ctx = egui::Context::default();
        let draw = |c: &mut Controls, events| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ui| {
                    c.surface_controls(ui);
                },
            );
            output.textures_delta.clear();
        };
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let click = |pos| {
            vec![
                egui::Event::PointerMoved(pos),
                button(pos, true),
                button(pos, false),
            ]
        };
        draw(&mut c, vec![]);
        let toggle = c.workspace.layout.viewport_buttons["displacement-toggle"];
        draw(&mut c, click(toggle.center()));
        let before = c.session.view_state().displacement;
        assert!(before.enabled);
        draw(&mut c, vec![]);
        let slider = c.workspace.layout.viewport_buttons["displacement-strength"];
        let start = egui::pos2(slider.left() + 25., slider.center().y);
        let end = egui::pos2(slider.left() + 65., slider.center().y);
        draw(
            &mut c,
            vec![egui::Event::PointerMoved(start), button(start, true)],
        );
        draw(&mut c, vec![egui::Event::PointerMoved(end)]);
        draw(&mut c, vec![button(end, false)]);
        assert!(c.session.view_state().displacement.strength > before.strength);
        assert_eq!(c.session().snapshot().unwrap(), original);
        draw(&mut c, click(toggle.center()));
        assert!(!c.session.view_state().displacement.enabled);
    }
    #[test]
    fn turntable_is_opt_in_and_only_animates_the_3d_camera() {
        let mut c = controls();
        let ctx = egui::Context::default();
        let original = c.session().view_state().camera;
        frame(&mut c, &ctx, vec![], false);
        assert_eq!(c.session().view_state().camera, original);
        c.preview.turntable = true;
        let generation = c.session().snapshot().unwrap().generation;
        frame(&mut c, &ctx, vec![], false);
        let animated = c.session().view_state().camera;
        assert!(animated.yaw > original.yaw && animated.yaw - original.yaw < 0.01);
        assert_eq!(animated.pitch, original.pitch);
        assert_eq!(animated.distance, original.distance);
        assert_eq!(c.session().snapshot().unwrap().generation, generation);
        assert_eq!(c.session().history().undo_entries, 0);
        c.action(UiAction::Request(CommandRequest::SetMode {
            mode: ViewMode::TwoD,
        }));
        frame(&mut c, &ctx, vec![], false);
        assert_eq!(c.session().view_state().camera, animated);
    }
    #[test]
    fn focused_viewport_f_resets_camera_without_changing_material_history() {
        let mut c = controls();
        let ctx = egui::Context::default();
        c.select_preview_mesh(PreviewMesh::Plane);
        assert!(c.preview.fit_pending);
        c.action(UiAction::Request(CommandRequest::SetCamera {
            camera: texelith_core::Camera {
                yaw: 1.,
                pitch: -0.4,
                distance: 8.,
                ..Default::default()
            },
        }));
        let generation = c.session().snapshot().unwrap().generation;
        frame(&mut c, &ctx, vec![], true);
        frame(
            &mut c,
            &ctx,
            vec![egui::Event::Key {
                key: egui::Key::F,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
            false,
        );
        assert_eq!(
            c.session().view_state().camera,
            crate::compare::reset_camera(&c.session().view_state().mesh)
        );
        assert_eq!(c.session().snapshot().unwrap().generation, generation);
        assert_eq!(c.session().history().undo_entries, 0);
    }
    #[test]
    fn camera_buttons_leave_plain_clicks_to_tools() {
        let mut c = controls();
        let ctx = egui::Context::default();
        frame(&mut c, &ctx, vec![], false);
        let start = egui::pos2(100., 100.);
        let end = egui::pos2(150., 150.);
        let drag = |c: &mut Controls, button, modifiers| {
            let event = |pos, pressed| egui::Event::PointerButton {
                pos,
                button,
                pressed,
                modifiers,
            };
            frame(
                c,
                &ctx,
                vec![egui::Event::PointerMoved(start), event(start, true)],
                false,
            );
            frame(c, &ctx, vec![egui::Event::PointerMoved(end)], false);
            frame(c, &ctx, vec![event(end, false)], false);
        };
        let original = c.session().view_state().camera;
        drag(&mut c, egui::PointerButton::Primary, egui::Modifiers::NONE);
        drag(
            &mut c,
            egui::PointerButton::Secondary,
            egui::Modifiers::NONE,
        );
        assert_eq!(c.session().view_state().camera, original);
        drag(&mut c, egui::PointerButton::Primary, egui::Modifiers::ALT);
        let orbit = c.session().view_state().camera;
        assert!(orbit.yaw > original.yaw && orbit.pitch > original.pitch);
        drag(&mut c, egui::PointerButton::Secondary, egui::Modifiers::ALT);
        let dolly = c.session().view_state().camera;
        assert!(dolly.distance > orbit.distance);
        assert_eq!(dolly.yaw, orbit.yaw);
        drag(&mut c, egui::PointerButton::Middle, egui::Modifiers::NONE);
        let pan = c.session().view_state().camera;
        assert_ne!(pan.target, dolly.target);
        assert_eq!(pan.yaw, dolly.yaw);
        assert_eq!(pan.distance, dolly.distance);
        frame(
            &mut c,
            &ctx,
            vec![egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Unknown,
                delta: egui::vec2(0., 120.),
                modifiers: egui::Modifiers::NONE,
            }],
            false,
        );
        assert!(c.session().view_state().camera.distance < pan.distance);
    }
}
