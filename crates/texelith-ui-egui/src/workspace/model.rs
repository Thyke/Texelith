use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use egui::{Align2, Color32, Rect, Ui, Vec2};
use texelith_core::{
    CommandRequest, LayerKind, MapKind, MeshBakeSettings, MeshData, MeshMapOrigin, NodeId,
    ParameterAddress, ParameterId, ParameterValue, Placement, Projection, ViewMode, WorkspaceMode,
};
use texelith_gpu::mesh_maps::ModelBakeStatus;

use super::{
    labels::text,
    studio::{Icon, small_button},
};
use crate::{command_adapter::UiAction, controls::Controls, display::NativePreview, theme};

const MAPS: [(usize, &str); 4] = [
    (1, "model-map-curvature"),
    (2, "model-map-ao"),
    (0, "model-map-normal"),
    (3, "model-map-id"),
];

fn map_chip(
    origin: &MeshMapOrigin,
    status: Option<&ModelBakeStatus>,
) -> (&'static str, &'static str) {
    if matches!(origin, MeshMapOrigin::Imported(_)) {
        ("⬆", "model-map-imported")
    } else if matches!(status, Some(ModelBakeStatus::Ready { .. })) {
        ("✓", "model-map-baked")
    } else {
        ("·", "model-map-missing")
    }
}

pub(crate) struct State {
    pub resolution: u32,
    pub retry_bake: bool,
    pub cancel_bake: bool,
    pub bake_status: Option<ModelBakeStatus>,
    pub mesh_thumbnail: Option<Arc<NativePreview>>,
    wire: Option<egui::TextureHandle>,
    bake_settings: Option<MeshBakeSettings>,
    import_open: bool,
    pub projection_tool: bool,
    pub smart_applied: bool,
    tour_completed: Option<Instant>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            resolution: 2048,
            retry_bake: false,
            cancel_bake: false,
            bake_status: None,
            mesh_thumbnail: None,
            wire: None,
            bake_settings: None,
            import_open: false,
            projection_tool: false,
            smart_applied: false,
            tour_completed: None,
        }
    }
}

impl State {
    pub(crate) fn refresh_geometry(&mut self) {
        self.wire = None;
        self.mesh_thumbnail = None;
        self.retry_bake = true;
        self.bake_status = None;
    }
}

impl Controls {
    pub(crate) fn in_model_workspace(&self) -> bool {
        self.session.view_state().workspace == WorkspaceMode::Model
    }

    pub(crate) fn model_preview_waits_for_bake(&self) -> bool {
        self.session.model_binding().is_some()
            && !matches!(
                self.workspace.model.bake_status,
                Some(ModelBakeStatus::Ready { .. })
            )
            && self.session.layer_document().is_some_and(|document| {
                document.layers.walk().any(|layer| {
                    !layer.placement.projection.is_uv()
                    || layer.mask.iter().flat_map(|mask| &mask.items).any(|item| {
                        matches!(&item.kind, texelith_core::MaskItemKind::Component { source, .. }
                                if item.enabled && source.is_mesh_component())
                    })
                })
            })
    }

    pub(crate) fn model_viewport_controls(&mut self, ui: &mut Ui) {
        if !self.session.has_document() {
            let position = ui.available_rect_before_wrap().center();
            egui::Area::new(egui::Id::unique("model-start"))
                .pivot(Align2::CENTER_CENTER)
                .fixed_pos(position)
                .show(ui.ctx(), |ui| {
                    egui::Frame::group(ui.style())
                        .fill(theme::PANEL)
                        .inner_margin(24.)
                        .show(ui, |ui| {
                            ui.set_width((ui.ctx().content_rect().width() * 0.75).min(380.));
                            ui.heading(text("workspace-model"));
                            ui.label(text("model-start-hint"));
                            ui.horizontal(|ui| {
                                ui.label(text("model-resolution"));
                                for side in [1024, 2048, 4096] {
                                    ui.selectable_value(
                                        &mut self.workspace.model.resolution,
                                        side,
                                        format!("{}K", side / 1024),
                                    );
                                }
                            });
                            if theme::primary_button(
                                ui,
                                text("workspace-model-open"),
                                !self.project_busy(),
                                Icon::Folder,
                                theme::PrimaryButtonStyle::Panel,
                            )
                            .clicked()
                            {
                                self.browse_preview_asset(true);
                            }
                            self.model_feedback(ui);
                        });
                });
            return;
        }
        self.library_canvas_drop(ui);
        let bar = egui::Frame::group(ui.style())
            .fill(theme::PANEL)
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    ui.add_enabled(
                        false,
                        egui::Button::new(format!("{}  UV0  ▾", text("model-texture-set"))),
                    )
                    .on_disabled_hover_text(text("model-single-set"));
                    if theme::segment(ui, self.model_uv_visible(), text("model-uv-view")).clicked()
                    {
                        self.toggle_model_uv();
                    }
                    if let Some((node, placement)) = self.selected_model_placement() {
                        self.model_projection_controls(ui, node, placement);
                    } else {
                        ui.add_enabled(false, egui::Button::new(text("model-projection")))
                            .on_disabled_hover_text(text("model-select-material"));
                    }
                });
            });
        self.workspace.layout.viewport_toolbar = Some(bar.response.rect);
    }

    fn model_feedback(&self, ui: &mut Ui) {
        if self.project_busy() {
            ui.spinner();
            ui.label(text("processing"));
            ui.ctx().request_repaint_after(Duration::from_millis(50));
        }
        if !self.projects.feedback.is_empty() {
            ui.label(&self.projects.feedback);
        }
    }

    pub(crate) fn model_card(&mut self, ui: &mut Ui) {
        let Some(model) = &self.projects.model else {
            return;
        };
        let name = model
            .path()
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let mut args = fluent_bundle::FluentArgs::new();
        args.set(
            "triangles",
            format!("{:.1}", model.geometry.mesh.indices.len() as f64 / 3000.),
        );
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            theme::section_label(ui, text("workspace-model"));
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(egui::vec2(64., 52.), egui::Sense::hover());
                if let Some(thumbnail) = &self.workspace.model.mesh_thumbnail {
                    thumbnail.paint(ui, rect, unit_uv(), rect);
                }
                ui.vertical(|ui| {
                    ui.add(egui::Label::new(egui::RichText::new(&name).strong()).truncate())
                        .on_hover_text(&name);
                    ui.weak(super::labels::format("model-summary", Some(&args)));
                });
            });
            if ui
                .add_enabled(
                    !self.document_busy(),
                    egui::Button::new(text("model-replace")),
                )
                .clicked()
            {
                self.browse_preview_asset(true);
            }
            theme::separator(ui);
            ui.strong(text("model-mesh-maps"));
            let binding = self.session.model_binding().expect("loaded model");
            let maps = &binding.mesh_maps;
            let settings = maps.settings;
            let origins = [&maps.normal, &maps.curvature, &maps.ao, &maps.id];
            let status = self.workspace.model.bake_status.as_ref();
            ui.horizontal_wrapped(|ui| {
                for (slot, key) in MAPS {
                    let (mark, hint) = map_chip(origins[slot], status);
                    ui.add(
                        egui::Button::new(format!("{} {mark}", text(key)))
                            .sense(egui::Sense::hover()),
                    )
                    .on_hover_text(text(hint));
                }
            });
            if let Some(ModelBakeStatus::Baking(progress)) = status {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.add(
                        egui::ProgressBar::new(
                            progress.completed as f32 / progress.total.max(1) as f32,
                        )
                        .desired_width(90.)
                        .show_percentage(),
                    );
                    if ui.small_button(text("model-cancel")).clicked() {
                        self.workspace.model.cancel_bake = true;
                    }
                });
                ui.ctx().request_repaint_after(Duration::from_millis(35));
            } else if let Some(ModelBakeStatus::Failed(error)) = status {
                ui.colored_label(ui.visuals().error_fg_color, error);
            }
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(!self.document_busy(), egui::Button::new(text("model-bake")))
                    .clicked()
                {
                    self.workspace.model.bake_settings = Some(settings);
                }
                if ui
                    .add_enabled(
                        !self.document_busy(),
                        egui::Button::new(text("model-import")),
                    )
                    .clicked()
                {
                    self.workspace.model.import_open = true;
                }
            });
            self.model_feedback(ui);
        });
        self.model_dialogs(ui);
    }

    fn model_dialogs(&mut self, ui: &Ui) {
        if let Some(mut settings) = self.workspace.model.bake_settings {
            let mut apply = false;
            let modal = egui::Modal::new(egui::Id::unique("model-bake")).show(ui.ctx(), |ui| {
                ui.heading(text("model-bake"));
                ui.add(
                    egui::Slider::new(&mut settings.ao_samples, 1..=128)
                        .text(text("model-bake-samples")),
                );
                ui.add(
                    egui::Slider::new(&mut settings.padding, 0..=32)
                        .text(text("model-bake-padding")),
                );
                ui.horizontal(|ui| {
                    apply = ui.button(text("model-start-bake")).clicked();
                    if ui.button(text("model-cancel")).clicked() {
                        ui.close();
                    }
                });
            });
            self.workspace.model.bake_settings =
                (!apply && !modal.should_close()).then_some(settings);
            if apply {
                self.action(UiAction::FocusLost);
                let mut binding = self.session.model_binding().expect("loaded model").clone();
                binding.mesh_maps.settings = settings;
                match self.session.update_model_binding(binding) {
                    Ok(()) => {
                        self.workspace.model.retry_bake = true;
                        self.render_revision += 1;
                    }
                    Err(error) => self.projects.feedback = error.to_string(),
                }
            }
        }
        if self.workspace.model.import_open {
            let mut assign = None;
            let modal = egui::Modal::new(egui::Id::unique("model-import")).show(ui.ctx(), |ui| {
                ui.heading(text("model-import-heading"));
                ui.label(text("model-import-hint"));
                let enabled = self.native_files.enabled && !self.document_busy();
                for (slot, key) in MAPS {
                    if ui
                        .add_enabled(enabled, egui::Button::new(text(key)))
                        .clicked()
                    {
                        assign = Some(slot);
                    }
                }
                if ui.button(text("model-done")).clicked() {
                    ui.close();
                }
                self.model_feedback(ui);
            });
            self.workspace.model.import_open = !modal.should_close();
            if let Some(slot) = assign
                && let Some(path) = rfd::FileDialog::new()
                    .set_title(text("model-import-heading"))
                    .add_filter("PNG / JPEG", &["png", "jpg", "jpeg"])
                    .pick_file()
            {
                self.import_mesh_map(slot, path);
            }
        }
    }

    pub(crate) fn model_uv_visible(&self) -> bool {
        self.session.view_state().mode == ViewMode::TwoD
    }

    pub(crate) fn toggle_model_uv(&mut self) {
        self.preview.split_view = false;
        let fit_pending = self.preview.fit_pending;
        let mode = if self.model_uv_visible() {
            ViewMode::ThreeD
        } else {
            ViewMode::TwoD
        };
        self.action(UiAction::Request(CommandRequest::SetMode { mode }));
        self.preview.fit_pending = fit_pending;
    }

    pub(crate) fn selected_model_placement(&self) -> Option<(NodeId, Placement)> {
        let node = self.session.view_state().selected_layer?;
        let document = self.session.layer_document()?;
        let layer = document.layers.layer(texelith_core::LayerId(node.0))?;
        matches!(layer.kind, LayerKind::Material { .. }).then_some((node, layer.placement))
    }

    pub(crate) fn model_projection_controls(
        &mut self,
        ui: &mut Ui,
        node: NodeId,
        placement: Placement,
    ) {
        let address = ParameterAddress {
            node,
            parameter: ParameterId::LayerPlacement,
        };
        ui.label(text("model-projection"));
        let is_uv = placement.projection.is_uv();
        for (uv, key) in [
            (true, "model-projection-uv"),
            (false, "model-projection-box"),
        ] {
            if theme::segment(ui, is_uv == uv, text(key)).clicked() && is_uv != uv {
                let projection = if uv {
                    Projection::Uv
                } else {
                    Projection::Box {
                        scale: 1.,
                        rotation: [0.; 3],
                        seam_softness: 0.5,
                    }
                };
                self.action(UiAction::Change {
                    address,
                    value: ParameterValue::Placement(Placement {
                        projection,
                        ..placement
                    }),
                });
            }
        }
        if let Projection::Box {
            scale,
            rotation,
            mut seam_softness,
        } = placement.projection
        {
            let response = ui.add(
                egui::Slider::new(&mut seam_softness, 0.0..=1.0).text(text("model-seam-softness")),
            );
            let next = Placement {
                projection: Projection::Box {
                    scale,
                    rotation,
                    seam_softness,
                },
                ..placement
            };
            self.apply_parameter_responses(
                ui,
                address,
                ParameterValue::Placement(next),
                &[response],
            );
        }
    }

    pub(crate) fn paint_model_uv_wire(&mut self, ui: &Ui, rect: Rect, clip: Rect) {
        let Some(model) = &self.projects.model else {
            return;
        };
        let texture = self.workspace.model.wire.get_or_insert_with(|| {
            ui.ctx().load_texture(
                "model UV0 wire",
                model.uv_wire.clone(),
                egui::TextureOptions::LINEAR,
            )
        });
        ui.painter()
            .with_clip_rect(clip.intersect(ui.clip_rect()))
            .image(texture.id(), rect, unit_uv(), Color32::WHITE);
    }

    pub(crate) fn model_overlays(&mut self, ui: &Ui, bounds: Rect) {
        if self.workspace.interface_hidden {
            return;
        }
        let bounds = bounds.shrink(theme::SM);
        let area = |key, anchor, pos| {
            egui::Area::new(egui::Id::unique(key))
                .pivot(anchor)
                .fixed_pos(pos)
                .order(egui::Order::Foreground)
                .constrain_to(bounds)
        };
        area("model-tools", Align2::LEFT_TOP, bounds.left_top()).show(ui.ctx(), |ui| {
            egui::Frame::group(ui.style()).show(ui, |ui| {
                if small_button(
                    ui,
                    Icon::Select,
                    &text("model-select"),
                    !self.workspace.model.projection_tool,
                )
                .clicked()
                {
                    self.workspace.model.projection_tool = false;
                }
                for (icon, key) in [
                    (Icon::Brush, "tool-brush"),
                    (Icon::Eraser, "tool-eraser"),
                    (Icon::Fill, "model-fill"),
                ] {
                    ui.add_enabled_ui(false, |ui| small_button(ui, icon, &text(key), false))
                        .inner
                        .on_disabled_hover_text(text("model-paint-later"));
                }
                let enabled = self.selected_model_placement().is_some();
                if ui
                    .add_enabled_ui(enabled, |ui| {
                        small_button(
                            ui,
                            Icon::Cube,
                            &text("model-projection"),
                            self.workspace.model.projection_tool,
                        )
                    })
                    .inner
                    .on_disabled_hover_text(text("model-select-material"))
                    .clicked()
                {
                    self.workspace.model.projection_tool = true;
                    self.workspace.inspector_open = Some(true);
                    self.workspace.mix_mask_view = None;
                    self.workspace.mix_mask_item = None;
                    self.end_mask_view();
                }
            });
        });
        if bounds.height() > 230. {
            area("model-uv-inset", Align2::LEFT_BOTTOM, bounds.left_bottom()).show(
                ui.ctx(),
                |ui| {
                    egui::Frame::group(ui.style()).show(ui, |ui| {
                        let side = (bounds.width() * 0.22).clamp(64., 144.);
                        let (rect, response) =
                            ui.allocate_exact_size(Vec2::splat(side), egui::Sense::click());
                        ui.painter().rect_filled(rect, 0., theme::BACKGROUND);
                        if let Some(cached) = self.workspace.thumbnails.get_mut(&MapKind::Albedo) {
                            let texture = cached.texture.get_or_insert_with(|| {
                                ui.ctx().load_texture(
                                    "model UV0 albedo",
                                    cached.image.clone(),
                                    egui::TextureOptions::LINEAR,
                                )
                            });
                            ui.painter()
                                .image(texture.id(), rect, unit_uv(), Color32::WHITE);
                        }
                        self.paint_model_uv_wire(ui, rect, rect);
                        if response.on_hover_text(text("model-uv-view")).clicked() {
                            self.toggle_model_uv();
                        }
                    });
                },
            );
        }
        if bounds.width() >= 265. && bounds.height() > 230. {
            let mut anchor = bounds.right_bottom();
            if bounds.width() < 400. {
                anchor.y -= 110.;
            }
            area("model-first-run", Align2::RIGHT_BOTTOM, anchor)
                .show(ui.ctx(), |ui| self.model_first_run(ui));
        }
    }

    fn model_first_run(&mut self, ui: &mut Ui) {
        if self.library.settings.model_tour_dismissed {
            return;
        }
        let document = self.session.layer_document().expect("active model");
        let base = document
            .layers
            .layers
            .iter()
            .any(|layer| matches!(layer.kind, LayerKind::Material { .. }));
        let painted = document.layers.walk().any(
            |layer| matches!(&layer.kind, LayerKind::Paint { strokes, .. } if !strokes.is_empty()),
        );
        let third = painted || self.workspace.model.smart_applied;
        // Give the final checkmark time to register before folding the card away.
        if base && third {
            self.workspace
                .model
                .tour_completed
                .get_or_insert_with(Instant::now);
        }
        if let Some(completed) = self.workspace.model.tour_completed {
            let delay = Duration::from_secs(3);
            if completed.elapsed() >= delay {
                self.dismiss_model_tour();
                return;
            }
            ui.ctx()
                .request_repaint_after(delay.saturating_sub(completed.elapsed()));
        }
        egui::Frame::group(ui.style())
            .fill(theme::PANEL)
            .stroke(egui::Stroke::new(1., theme::ACCENT))
            .inner_margin(theme::MD)
            .show(ui, |ui| {
                ui.set_width(228.);
                ui.horizontal(|ui| {
                    ui.strong(text("model-first-run"));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .small_button("×")
                            .on_hover_text(text("model-dismiss"))
                            .clicked()
                        {
                            self.dismiss_model_tour();
                        }
                    });
                });
                for (index, (key, done)) in [
                    ("model-step-load", true),
                    ("model-step-base", base),
                    ("model-step-smart", third),
                ]
                .into_iter()
                .enumerate()
                {
                    let caption = format!("{}  {}", index + 1, text(key));
                    if done {
                        ui.colored_label(theme::SUCCESS, format!("{caption}  ✓"));
                    } else {
                        ui.label(caption);
                    }
                }
            });
    }
    fn dismiss_model_tour(&mut self) {
        self.library.settings.model_tour_dismissed = true;
        self.library.save_settings();
    }
}

fn unit_uv() -> Rect {
    Rect::from_min_size(egui::Pos2::ZERO, Vec2::splat(1.))
}

/// A bounded overlay texture keeps dense triangulations out of the per-frame egui mesh.
pub(crate) fn uv_wire(mesh: &MeshData) -> egui::ColorImage {
    const SIDE: usize = 512;
    let mut image = egui::ColorImage::filled([SIDE, SIDE], Color32::TRANSPARENT);
    for tri in mesh.indices.as_chunks::<3>().0 {
        for (a, b) in [(tri[0], tri[1]), (tri[1], tri[2]), (tri[2], tri[0])] {
            let a = mesh.vertices[a as usize].uv.map(f64::from);
            let b = mesh.vertices[b as usize].uv.map(f64::from);
            let d = [b[0] - a[0], b[1] - a[1]];
            let (mut start, mut end) = (0.0_f64, 1.0_f64);
            for axis in 0..2 {
                if d[axis] == 0. {
                    if !(0. ..=1.).contains(&a[axis]) {
                        start = 2.;
                    }
                } else {
                    let lo = -a[axis] / d[axis];
                    let hi = (1. - a[axis]) / d[axis];
                    start = start.max(lo.min(hi));
                    end = end.min(lo.max(hi));
                }
            }
            if start > end {
                continue;
            }
            let steps = ((end - start) * d[0].abs().max(d[1].abs()) * SIDE as f64)
                .ceil()
                .clamp(1., SIDE as f64) as usize;
            for i in 0..=steps {
                let t = start + (end - start) * i as f64 / steps as f64;
                let [x, y] = [a[0] + d[0] * t, a[1] + d[1] * t]
                    .map(|v| (v * (SIDE - 1) as f64).round() as usize);
                if x < SIDE && y < SIDE {
                    image.pixels[y * SIDE + x] = Color32::from_white_alpha(155);
                }
            }
        }
    }
    image
}

#[cfg(test)]
mod tests {
    use super::*;
    use texelith_core::{Extent, MeshAssetRef, OpaqueLocator, SolidValues};

    fn frame(c: &mut Controls, ctx: &egui::Context, events: Vec<egui::Event>) -> egui::FullOutput {
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(900., 600.),
                )),
                focused: true,
                events,
                ..Default::default()
            },
            |ui| {
                c.model_viewport_controls(ui);
                if c.session.has_document() {
                    c.model_first_run(ui);
                }
            },
        );
        output.textures_delta.clear();
        output
    }

    fn label_position(output: &egui::FullOutput, label: &str) -> Option<egui::Pos2> {
        fn find(shape: &egui::Shape, label: &str) -> Option<egui::Pos2> {
            match shape {
                egui::Shape::Text(text) if text.galley.job.text == label => {
                    Some(text.pos + text.galley.size() * 0.5)
                }
                egui::Shape::Vec(shapes) => shapes.iter().find_map(|shape| find(shape, label)),
                _ => None,
            }
        }
        output
            .shapes
            .iter()
            .find_map(|shape| find(&shape.shape, label))
    }

    fn click(c: &mut Controls, ctx: &egui::Context, label: &str) {
        frame(c, ctx, vec![]);
        let output = frame(c, ctx, vec![]);
        let pos = label_position(&output, label).unwrap_or_else(|| panic!("missing {label}"));
        for pressed in [true, false] {
            frame(
                c,
                ctx,
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
        }
    }

    #[test]
    fn model_start_projection_uv_and_first_run_controls() {
        let ctx = egui::Context::default();
        let mut c = Controls::new_material();
        for mode in [WorkspaceMode::Mix, WorkspaceMode::Model] {
            c.action(UiAction::Request(CommandRequest::SetWorkspace { mode }));
        }
        let mut output = frame(&mut c, &ctx, vec![]);
        if label_position(&output, &text("workspace-model-open")).is_none() {
            output = frame(&mut c, &ctx, vec![]);
        }
        assert!(label_position(&output, &text("workspace-model-open")).is_some());
        click(&mut c, &ctx, "1K");
        assert_eq!(c.workspace.model.resolution, 1024);
        let mesh = OpaqueLocator("fixture.obj".into());
        let extent = Extent::new(1024, 1024).unwrap();
        c.session
            .dispatch(CommandRequest::NewModel {
                mesh: mesh.clone(),
                extent,
            })
            .unwrap();
        c.session
            .complete_model_import(
                mesh,
                extent,
                MeshAssetRef {
                    relative_path: "fixture.obj".into(),
                    content_hash: [7; 32],
                },
            )
            .unwrap();
        c.adapter.sync(&c.session);
        assert_eq!(
            c.session.material_intent(),
            texelith_core::MaterialIntent::UvTexture
        );
        let output = frame(&mut c, &ctx, vec![]);
        assert!(label_position(&output, &format!("1  {}  ✓", text("model-step-load"))).is_some());
        c.action(UiAction::Request(CommandRequest::AddMaterialSolid {
            values: SolidValues {
                albedo: [0.4; 3],
                roughness: 0.5,
                metallic: 0.,
                height: 0.5,
            },
        }));
        let undo = c.session.history().undo_entries;
        click(&mut c, &ctx, &text("model-projection-box"));
        assert!(!c.selected_model_placement().unwrap().1.projection.is_uv());
        assert_eq!(c.session.history().undo_entries, undo + 1);
        c.action(UiAction::UndoShortcut);
        assert!(c.selected_model_placement().unwrap().1.projection.is_uv());
        click(&mut c, &ctx, &text("model-uv-view"));
        assert!(c.model_uv_visible());
        let output = frame(&mut c, &ctx, vec![]);
        assert!(label_position(&output, &format!("2  {}  ✓", text("model-step-base"))).is_some());
        c.insert_builtin_smart(
            crate::library::smart::builtin_index("edge-wear").unwrap(),
            None,
        )
        .unwrap();
        let output = frame(&mut c, &ctx, vec![]);
        assert!(label_position(&output, &format!("3  {}  ✓", text("model-step-smart"))).is_some());
        assert!(c.workspace.model.tour_completed.is_some());
        click(&mut c, &ctx, "×");
        let saved = serde_json::to_string(&c.library.settings).unwrap();
        c.library.settings = serde_json::from_str(&saved).unwrap();
        assert!(c.library.settings.model_tour_dismissed);
        let output = frame(&mut c, &ctx, vec![]);
        assert!(label_position(&output, &text("model-first-run")).is_none());
        for mode in [WorkspaceMode::Paint, WorkspaceMode::Export] {
            c.action(UiAction::Request(CommandRequest::SetWorkspace { mode }));
            assert!(c.session.model_binding().is_some());
        }
        c.action(UiAction::Request(CommandRequest::SetWorkspace {
            mode: WorkspaceMode::Mix,
        }));
        assert!(c.session.model_binding().is_none());
        c.action(UiAction::Request(CommandRequest::SetWorkspace {
            mode: WorkspaceMode::Model,
        }));
        assert!(c.session.model_binding().is_some());
    }

    #[test]
    fn model_map_chips_follow_bake_and_import_state() {
        let baked = MeshMapOrigin::Baked;
        let imported = MeshMapOrigin::Imported(MeshAssetRef {
            relative_path: "curvature.png".into(),
            content_hash: [1; 32],
        });
        let pending = ModelBakeStatus::Baking(texelith_gpu::mesh_maps::BakeProgress {
            completed: 1,
            total: 66,
            cache_hit: false,
        });
        let ready = ModelBakeStatus::Ready {
            elapsed: Duration::from_millis(410),
            cache_hit: false,
        };
        assert_eq!(map_chip(&baked, Some(&pending)).0, "·");
        assert_eq!(map_chip(&baked, Some(&ready)).0, "✓");
        assert_eq!(map_chip(&baked, Some(&ModelBakeStatus::Cancelled)).0, "·");
        assert_eq!(map_chip(&imported, Some(&pending)).0, "⬆");
        assert_eq!(map_chip(&imported, Some(&ready)).0, "⬆");
    }
}
