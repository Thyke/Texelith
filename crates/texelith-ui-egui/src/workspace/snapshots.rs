//! Native Layer Studio matrix. Run once empty and once with --input.
use crate::{
    command_adapter::UiAction,
    controls::{Controls, LayerPhotoKind},
    inspectors::{PaintPhase, PaintSettings},
    library::smart::BUILTINS,
    material_ui::snapshots::Captures,
};
use std::{
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
    time::{Duration, Instant},
};
use texelith_core::*;

#[derive(serde::Serialize)]
pub(crate) struct ResizeCapture {
    pub held_size: [usize; 2],
    pub captured_size: [usize; 2],
    pub frame_after_timeout: Option<u8>,
}

/// Diagnostic transfer submissions make the native configure/submit race
/// observable even if the material worker finishes between resize events.
#[derive(Default)]
pub(crate) struct ResizeProbeLoad {
    deadline: OnceLock<Instant>,
    enabled: AtomicBool,
    in_flight: AtomicU32,
}

impl ResizeProbeLoad {
    fn arm(&self) -> Result<bool, &'static str> {
        let now = Instant::now();
        let deadline = self.deadline.get_or_init(|| now + Duration::from_secs(10));
        if now >= *deadline {
            return Err("DX12 growing resize did not elicit a configure timeout within 10 seconds");
        }
        self.enabled.store(true, Ordering::Release);
        Ok(self.in_flight.load(Ordering::Acquire) != 0)
    }

    pub fn stop(&self) {
        self.enabled.store(false, Ordering::Release);
    }

    /// Called only on the completion thread. Keep at most two transfers on
    /// the shared queue, so another submission can land during configure's wait.
    pub fn pump(self: &Arc<Self>, gpu: &crate::SharedGpu, buffer: &wgpu::Buffer) -> bool {
        if !self.enabled.load(Ordering::Acquire)
            || self
                .deadline
                .get()
                .is_none_or(|deadline| Instant::now() >= *deadline)
        {
            return false;
        }
        if self.in_flight.load(Ordering::Acquire) < 2 {
            let mut encoder = gpu
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("growing resize probe"),
                });
            encoder.clear_buffer(buffer, 0, None);
            self.in_flight.fetch_add(1, Ordering::AcqRel);
            let load = self.clone();
            encoder.on_submitted_work_done(move || {
                load.in_flight.fetch_sub(1, Ordering::AcqRel);
            });
            gpu.queue.submit([encoder.finish()]);
        }
        true
    }
}

#[derive(Default)]
pub(crate) struct Driver {
    stage: usize,
    started: Option<Instant>,
    requested: bool,
    pub(crate) last_capture_at: Option<Instant>,
    probe_width: Option<u32>,
    held_since_frame: Option<u64>,
}

impl Driver {
    /// Grow the native window during material updates, then hold the first
    /// growing size whose configure timed out. A screenshot of the right edge
    /// identifies the actual rendered frame independently of readback latency.
    pub fn probe_resize(
        &mut self,
        ctx: &egui::Context,
        retry: bool,
        load: &ResizeProbeLoad,
        on_capture: impl FnOnce(ResizeCapture) + Send + 'static,
    ) -> Result<(), &'static str> {
        let rect = ctx.content_rect();
        let scale = ctx.pixels_per_point();
        let width = (rect.width() * scale).round() as u32;
        let height = (rect.height() * scale).round() as u32;
        let frame = ctx.cumulative_frame_nr();
        if retry
            && self.probe_width == Some(width)
            && width > 1920
            && self.held_since_frame.is_none()
        {
            self.held_since_frame = Some(frame);
            ctx.request_screenshot(move |image| {
                let pixel = image[(image.width() - 1, image.height() / 2)];
                let frame_after_timeout = match [pixel.r(), pixel.g(), pixel.b()] {
                    [255, 0, 0] => Some(1),
                    [0, 255, 0] => Some(2),
                    [0, 0, 255] => Some(3),
                    _ => None,
                };
                on_capture(ResizeCapture {
                    held_size: [width as usize, height as usize],
                    captured_size: image.size,
                    frame_after_timeout,
                });
            });
        } else if retry && self.held_since_frame.is_none() {
            // A timeout at the base width also needs a clean recovery paint.
            // Resume the growth probe on a later frame.
            ctx.request_repaint();
            return Ok(());
        }
        if let Some(first) = self.held_since_frame {
            let color = match frame - first {
                0 => egui::Color32::RED,
                1 => egui::Color32::GREEN,
                2 => egui::Color32::BLUE,
                _ => return Ok(()),
            };
            ctx.debug_painter().rect_filled(
                egui::Rect::from_min_max(
                    rect.right_center() - egui::vec2(8., 4.),
                    rect.right_center() + egui::vec2(0., 4.),
                ),
                0.,
                color,
            );
            ctx.request_repaint();
        } else if self.started.is_some() {
            if load.arm()? && self.probe_width.is_none_or(|w| w == width) {
                let next = if width >= 1984 { 1920 } else { width + 1 };
                self.probe_width = Some(next);
                ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(
                    next as f32 / scale,
                    height as f32 / scale,
                )));
            }
            ctx.request_repaint();
        }
        Ok(())
    }

    pub fn tick(
        &mut self,
        ctx: &egui::Context,
        c: &mut Controls,
        settled: bool,
        config: &crate::startup::Config,
        captures: &Captures,
    ) -> bool {
        if config.panel_cleanup_snapshots {
            return self.panel_cleanup(ctx, c, settled, config, captures);
        }
        if config.send_snapshots {
            return self.send_to_mix(ctx, c, settled, captures);
        }
        if let (Some(mesh), Some(photo)) = (&config.snapshot_model, &config.input) {
            if self.stage == 0
                && let Some([width, height]) = config.studio_snapshot_size
            {
                let desired = egui::vec2(width as f32, height as f32) / ctx.pixels_per_point();
                if (ctx.content_rect().size() - desired).abs().max_elem() > 1. {
                    ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(desired));
                    return false;
                }
            }
            return self.model(ctx, c, settled, mesh, photo, captures);
        }
        if let Some(mesh) = &config.snapshot_uv_mesh {
            return self.uv_texture(ctx, c, settled, mesh, captures);
        }
        if config.snapshot_flatten {
            return self.flatten(ctx, c, settled, captures);
        }
        if let Some(folder) = &config.snapshot_atlas {
            return self.atlas(ctx, c, settled, folder, captures);
        }
        if let Some(path) = &config.snapshot_mask_image {
            return self.linked_masks(ctx, c, settled, path, captures);
        }
        if let Some(source) = config.snapshot_surface {
            return self.procedural_surface(ctx, c, settled, source, captures);
        }
        if config.snapshot_weathering {
            return self.weathering(ctx, c, settled, captures);
        }
        if let Some(path) = &config.snapshot_placement {
            return self.surface_controls(ctx, c, settled, path, captures, false);
        }
        if let Some(path) = &config.snapshot_channels {
            return self.surface_controls(ctx, c, settled, path, captures, true);
        }
        let material = config.input.is_some();
        let requested_size = config.studio_snapshot_size;
        let map_states = 4 + crate::material_ui::MAPS.len();
        let smart_only = config.snapshot_smart.is_some()
            && config.snapshot_decal.is_none()
            && config.snapshot_material.is_none()
            && !config.studio_resize_smoke;
        let states = if config.mix_snapshots {
            3
        } else if smart_only {
            1
        } else if material {
            map_states
                + if config.readme_snapshots {
                    8 + usize::from(config.snapshot_decal.is_some())
                        + usize::from(config.snapshot_material.is_some())
                        + 6 * usize::from(config.snapshot_mask)
                        + usize::from(config.snapshot_smart.is_some())
                } else {
                    1
                }
        } else {
            1
        };
        let size_count = if requested_size.is_some() { 1 } else { 3 };
        if self.stage == size_count * states {
            return true;
        }
        // A 3D capture needs a settled viewport render at the current extent.
        // Finish the resize probe in the initial 2D state before taking any
        // of the 19 captures or switching to a size-dependent material view.
        if config.studio_resize_smoke && self.started.is_some() && self.held_since_frame.is_none() {
            return false;
        }
        if material && c.session().snapshot().is_none() {
            return false;
        }
        let [width, height] =
            requested_size.unwrap_or([[1600, 1000], [1280, 800], [960, 600]][self.stage / states]);
        let state = self.stage % states;
        let smart = config.snapshot_smart.filter(|_| state == states - 1);
        let decal = config
            .snapshot_decal
            .as_ref()
            .filter(|_| state == map_states + 8);
        let material_stage = map_states + 8 + usize::from(config.snapshot_decal.is_some());
        let material_photo = config
            .snapshot_material
            .as_ref()
            .filter(|_| state == material_stage);
        let mask_properties = config.snapshot_mask && state == material_stage + 1;
        let mask_view = config.snapshot_mask && state == material_stage + 2;
        // Four Mix captures follow the mask ones, on the same material layer and mask.
        // The mask stack capture shows three items; the last capture shows the
        // blend diagnostic in the viewport.
        let mix_default = config.snapshot_mask && state == material_stage + 3;
        let mix_collapsed = config.snapshot_mask && state == material_stage + 4;
        let mix_mask_view = config.snapshot_mask && state == material_stage + 5;
        let mix_blend = config.snapshot_mask && state == material_stage + 6;
        let mix_stage = mix_default || mix_collapsed || mix_mask_view || mix_blend;
        let mask_stage = mask_properties || mask_view || mix_stage;
        let layer_photo = decal.is_some() || material_photo.is_some();
        // Set up the Mix with the same source image as a generated layer.
        if (smart.is_some() || (config.snapshot_mask && material_photo.is_some()))
            && c.active == crate::controls::DocumentFamily::Material
            && let Some(base) = &config.input
        {
            c.activate_document(crate::controls::DocumentFamily::Mix);
            c.request_layer_photo(LayerPhotoKind::Material, base.clone(), None);
            return false;
        }
        if c.batch_interactive_import.is_some() && self.started.is_none() {
            return false;
        }
        let review = config.readme_snapshots
            && state >= map_states + 4
            && !layer_photo
            && !mask_stage
            && smart.is_none();
        let paint = material
            && ((!config.readme_snapshots && state == map_states)
                || (review && state == map_states + 6)
                || layer_photo
                || mask_stage);
        // Fixed-size review captures specify physical pixels, including at 150% DPI.
        let scale = if requested_size.is_some() {
            ctx.pixels_per_point()
        } else {
            1.
        };
        let desired_size = egui::vec2(width as f32, height as f32) / scale;
        if self.probe_width.is_none()
            && self.started.is_none()
            && (ctx.content_rect().size() - desired_size).abs().max_elem() > 1.
        {
            // Resize only between settled states, before requesting new GPU work.
            // Reissuing InnerSize for every map also reconfigured unchanged surfaces.
            if !material || settled {
                eprintln!(
                    "Snapshot resize before state {state}: {:?} -> {desired_size:?}",
                    ctx.content_rect().size()
                );
                ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(desired_size));
            }
            return false;
        }
        let smart_name = smart.map(|index| format!("workspace-mix-{}", BUILTINS[index].id));
        let name = format!(
            "studio-{}-{width}x{height}",
            if config.mix_snapshots {
                ["mix-start", "mix-solid-smart", "generate-solid"][state]
            } else if let Some(name) = &smart_name {
                name
            } else if material {
                match state {
                    0..=3 => ["2d", "3d", "split", "export-options"][state],
                    _ if decal.is_some() => "workspace-decal",
                    _ if material_photo.is_some_and(|path| path.is_dir()) => {
                        "workspace-material-set"
                    }
                    _ if material_photo.is_some() => "workspace-material",
                    _ if mix_default => "workspace-mix",
                    _ if mix_collapsed => "workspace-mix-library-collapsed",
                    _ if mix_mask_view => "workspace-mix-maskview",
                    _ if mix_blend => "workspace-mix-blend",
                    _ if mask_properties => "workspace-mask",
                    _ if mask_view => "workspace-maskview",
                    _ if review => [
                        "workspace-generate",
                        "workspace-tile",
                        "workspace-paint",
                        "workspace-export",
                    ][state - map_states - 4],
                    _ if paint => "paint-layer",
                    11 => "seams-before",
                    12 => "seams-after",
                    13 => "tiled-before",
                    14 => "tiled-after",
                    _ => crate::material_ui::map_label(crate::material_ui::MAPS[state - 4]),
                }
            } else {
                "empty"
            }
        );
        if self.started.is_none() {
            eprintln!("Starting snapshot {name}");
            if config.readme_snapshots && self.stage == 0 {
                c.export_options.destination = r"C:\Textures\Texelith".into();
                c.export_options.material_name = match config
                    .input
                    .as_ref()
                    .and_then(|p| p.file_stem())
                    .and_then(|s| s.to_str())
                {
                    Some("rock_wall_08_diff_2k") => "Rock_Wall_PBR",
                    Some("wood_planks_diff_2k") => "Wood_Planks_PBR",
                    Some("rusty_metal_02_diff_2k") => "Rusty_Metal_PBR",
                    _ => "Red_Brick_PBR",
                }
                .into();
                // Bare metal is selected by color; the rusty orange stays dielectric.
                if config
                    .input
                    .as_ref()
                    .and_then(|p| p.file_stem())
                    .is_some_and(|s| s == "rusty_metal_02_diff_2k")
                {
                    // An empty painted mask is zero. Subtracting it preserves
                    // the color selection instead of the photo default of zero metal.
                    c.action(UiAction::Request(CommandRequest::ConfigureMaterial {
                        seamless: false,
                        painted_mask: true,
                    }));
                    let snapshot = c.session().snapshot().unwrap();
                    let node = snapshot.graph.material_outputs().unwrap()[&MapKind::Metallic].node;
                    let normal = snapshot.graph.material_outputs().unwrap()[&MapKind::Normal].node;
                    for (parameter, value) in [
                        (
                            ParameterId::PickedColor,
                            ParameterValue::Color([0.4, 0.4, 0.4]),
                        ),
                        (ParameterId::Radius, ParameterValue::Float(0.12)),
                        (ParameterId::Threshold, ParameterValue::Float(0.45)),
                    ] {
                        c.action(UiAction::Request(CommandRequest::SetParameter {
                            address: ParameterAddress { node, parameter },
                            value,
                            gesture: None,
                        }));
                    }
                    c.action(UiAction::Request(CommandRequest::SetParameter {
                        address: ParameterAddress {
                            node: normal,
                            parameter: ParameterId::Strength,
                        },
                        value: ParameterValue::Float(0.3),
                        gesture: None,
                    }));
                }
            }
            c.close_palette();
            c.preview.split_view = review || paint || smart.is_some() || matches!(state, 2 | 3);
            c.preview.revision += 1;
            c.workspace.inspector_open = paint.then_some(true);
            if config.mix_snapshots {
                let mode = if state == 2 {
                    WorkspaceMode::Generate
                } else {
                    WorkspaceMode::Mix
                };
                c.action(UiAction::Request(CommandRequest::SetWorkspace { mode }));
                c.workspace.inspector_open = Some(true);
                c.workspace.library_filter = super::library::LibraryFilter::Smart;
                if state == 1 {
                    c.add_library_entry(super::library::LibraryDrag::BuiltinSmart(2), None);
                    c.preview.split_view = true;
                    c.action(UiAction::Request(CommandRequest::SetMode {
                        mode: ViewMode::ThreeD,
                    }));
                }
            } else if material {
                let mode = if review {
                    [
                        WorkspaceMode::Generate,
                        WorkspaceMode::Tile,
                        WorkspaceMode::Paint,
                        WorkspaceMode::Export,
                    ][state - map_states - 4]
                } else if mix_stage || smart.is_some() {
                    WorkspaceMode::Mix
                } else if paint {
                    WorkspaceMode::Paint
                } else if state == 3 {
                    WorkspaceMode::Export
                } else {
                    WorkspaceMode::Generate
                };
                c.action(UiAction::Request(CommandRequest::SetWorkspace { mode }));
                if review && state == map_states + 4 {
                    c.action(UiAction::Request(CommandRequest::SetTiles {
                        tiles: Tiles::default(),
                    }));
                }
                if let Some(index) = smart {
                    if config.smart_thumbnail_dir.is_some()
                        && let Some(node) = c.session.view_state().selected_layer
                    {
                        let mut channels = LayerChannels::default();
                        channels.albedo.saturation = 0.0;
                        channels.albedo.brightness = 0.30;
                        c.action(UiAction::Change {
                            address: ParameterAddress {
                                node,
                                parameter: ParameterId::LayerChannels,
                            },
                            value: ParameterValue::LayerChannels(channels),
                        });
                    }
                    let plane_sample = config.studio_snapshot_only.is_some()
                        && BUILTINS[index].id == "moss-in-crevices";
                    if (plane_sample || config.smart_thumbnail_dir.is_some())
                        && let Some(node) = c.session.view_state().selected_layer
                    {
                        // Use the brick photo as the opaque ground under the moss.
                        c.action(UiAction::Change {
                            address: ParameterAddress {
                                node,
                                parameter: ParameterId::HeightBlend,
                            },
                            value: ParameterValue::Bool(false),
                        });
                    }
                    c.insert_builtin_smart(index, None)
                        .expect("insert the built-in smart material for this snapshot");
                    c.workspace.library_open = Some(true);
                    if plane_sample {
                        c.preview.split_view = false;
                        c.set_mix_preview_shape(Some(PreviewMesh::Plane));
                        if let Some(child) =
                            c.session.view_state().selected_layer.and_then(|group| {
                                let layer =
                                    c.session.layer_document()?.layers.layer(LayerId(group.0))?;
                                let LayerKind::Group { children } = &layer.kind else {
                                    return None;
                                };
                                children.first().map(|child| child.id.node())
                            })
                        {
                            c.action(UiAction::Request(CommandRequest::SelectLayer {
                                node: Some(child),
                            }));
                        }
                    } else {
                        c.workspace.library_filter = super::library::LibraryFilter::Smart;
                    }
                } else if mask_stage {
                    let layer = c
                        .session()
                        .view_state()
                        .selected_layer
                        .expect("snapshot material layer");
                    if mask_properties {
                        c.action(UiAction::Request(CommandRequest::AddMask { node: layer }));
                        if let Some(source) = config.snapshot_mask_source {
                            c.action(UiAction::Request(CommandRequest::SetMaskSource {
                                node: layer,
                                source,
                            }));
                        }
                    }
                    let snapshot = c.session().snapshot().expect("snapshot document");
                    let output = super::layers::layer_mask(&snapshot.graph, layer)
                        .expect("snapshot layer mask");
                    if mask_properties && let Some(breakup) = config.snapshot_mask_breakup {
                        c.action(UiAction::Change {
                            address: ParameterAddress {
                                node: output.node,
                                parameter: ParameterId::MaskBreakup,
                            },
                            value: ParameterValue::Float(breakup),
                        });
                    }
                    if mask_view {
                        c.select_mask_view(output);
                    }
                    if mix_mask_view || mix_blend {
                        snapshot_mask_stack(c, layer);
                    }
                    if mix_stage {
                        c.workspace.library_open = Some(!mix_collapsed);
                        c.workspace.mix_mask_view = mix_mask_view.then_some(layer);
                    }
                } else if paint {
                    if let Some(path) = material_photo {
                        if path.is_dir() {
                            if let Err(error) = c.request_snapshot_material_set(path) {
                                eprintln!("Snapshot material set {}: {error}", path.display());
                            }
                        } else {
                            c.request_layer_photo(LayerPhotoKind::Material, path.clone(), None);
                        }
                    } else {
                        c.add_paint_layer();
                        if let Some(path) = decal {
                            c.request_layer_photo(LayerPhotoKind::Decal, path.clone(), None);
                        } else if config.readme_snapshots {
                            paint_moss(c);
                        }
                    }
                } else if state >= 11 && !review {
                    c.action(UiAction::Request(CommandRequest::ConfigureMaterial {
                        seamless: matches!(state, 12 | 14),
                        painted_mask: false,
                    }));
                    c.action(UiAction::Request(CommandRequest::SetTiles {
                        tiles: Tiles {
                            count: 3,
                            ..Default::default()
                        },
                    }));
                    c.action(UiAction::Request(CommandRequest::InspectSeams {
                        enabled: state <= 12,
                    }));
                }
                if !mask_view {
                    c.action(UiAction::Request(CommandRequest::SelectMap {
                        map: if (review && paint)
                            || layer_photo
                            || mask_properties
                            || smart.is_some()
                        {
                            MapKind::Albedo
                        } else if review {
                            MapKind::Normal
                        } else if state >= 11 {
                            MapKind::Albedo
                        } else if state < 4 {
                            texelith_core::MapKind::Normal
                        } else {
                            crate::material_ui::MAPS[state - 4]
                        },
                    }));
                }
                c.action(UiAction::Request(CommandRequest::SetMode {
                    mode: if review || paint || smart.is_some() || matches!(state, 1..=3) {
                        ViewMode::ThreeD
                    } else {
                        ViewMode::TwoD
                    },
                }));
                if mix_blend {
                    // After the map selection above, which ends any blend view.
                    c.blend_view = c.session().view_state().selected_layer;
                }
            }
            self.started = Some(Instant::now());
        } else if self.requested {
            if captures.lock().unwrap().contains_key(&name) {
                self.last_capture_at = Some(Instant::now());
                // The last Mix capture removes the layer the earlier ones share.
                let keep_layer = config.snapshot_mask
                    && (material_photo.is_some() || (mask_stage && !mix_blend));
                if mix_stage {
                    c.workspace.library_open = None;
                    c.workspace.mix_mask_view = None;
                    c.blend_view = None;
                }
                if paint
                    && !keep_layer
                    && let Some(node) = c.session().view_state().selected_layer
                {
                    c.action(UiAction::Request(CommandRequest::RemoveLayer { node }));
                    c.set_brush_enabled(false);
                }
                self.stage += 1;
                self.started = None;
                self.requested = false;
            }
        } else if (decal.is_none() || c.selected_decal())
            && (material_photo.is_none() || c.selected_material_layer())
            && (!(material || (config.mix_snapshots && state == 1))
                || (settled && c.map_thumbnails_current()))
            && self.started.unwrap().elapsed() > Duration::from_millis(800)
        {
            if let (Some(index), Some(dir)) = (smart, &config.smart_thumbnail_dir) {
                use crate::library::{shaded_tile, write_thumbnail};
                let previews = &c.workspace.library_previews;
                let albedo = previews
                    .get(&MapKind::Albedo)
                    .expect("current albedo swatch");
                let height = previews
                    .get(&MapKind::Height)
                    .expect("current height swatch");
                let path = dir.join(format!("{}.png", BUILTINS[index].id));
                write_thumbnail(&path, &shaded_tile(albedo, Some(height)))
                    .expect("write rendered smart-material thumbnail");
            }
            let captures = captures.clone();
            ctx.request_screenshot(move |image| {
                captures.lock().unwrap().insert(name, image);
            });
            self.requested = true;
        }
        false
    }

    fn panel_cleanup(
        &mut self,
        ctx: &egui::Context,
        c: &mut Controls,
        settled: bool,
        config: &crate::startup::Config,
        captures: &Captures,
    ) -> bool {
        let names = [
            "mix-properties-height-off",
            "mix-properties-height-on",
            "export-default",
            "export-customise-packing",
            "library-smart-materials",
            "layers-rename-duplicate",
        ];
        let Some(&name) = names.get(self.stage) else {
            return true;
        };
        let desired = egui::vec2(1920., 1080.) / ctx.pixels_per_point();
        if (ctx.content_rect().size() - desired).abs().max_elem() > 1. {
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(desired));
            return false;
        }
        if c.active == crate::controls::DocumentFamily::Material {
            c.activate_document(crate::controls::DocumentFamily::Mix);
            c.request_layer_photo(
                LayerPhotoKind::Material,
                config.input.clone().expect("snapshot reference photo"),
                None,
            );
            return false;
        }
        let Some(node) = c.session.view_state().selected_layer else {
            return false;
        };
        if self.started.is_none() {
            c.workspace.inspector_open = Some(true);
            match self.stage {
                0 | 1 | 4 => c.action(UiAction::Change {
                    address: ParameterAddress {
                        node,
                        parameter: ParameterId::HeightBlend,
                    },
                    value: ParameterValue::Bool(self.stage == 1),
                }),
                2 | 3 => {
                    c.workspace.export_open = true;
                    c.export_options_mut().material_name = "Stone".into();
                    c.export_options_mut().destination = "C:/Textures/Stone".into();
                    c.packing.advanced = self.stage == 3;
                }
                5 => {
                    c.action(UiAction::Request(CommandRequest::RenameLayer {
                        node,
                        name: "Weathered stone".into(),
                    }));
                    c.duplicate_selected_layer();
                }
                _ => unreachable!(),
            }
            if self.stage == 1 {
                c.action(UiAction::Change {
                    address: ParameterAddress {
                        node,
                        parameter: ParameterId::HeightOffset,
                    },
                    value: ParameterValue::Float(0.35),
                });
            }
            if self.stage == 4 {
                c.workspace.export_open = false;
                c.packing.advanced = false;
                c.workspace.library_open = Some(true);
                c.workspace.library_filter = super::library::LibraryFilter::Smart;
            }
            self.started = Some(Instant::now());
        } else if self.requested {
            if captures.lock().unwrap().contains_key(name) {
                self.stage += 1;
                self.started = None;
                self.requested = false;
            }
        } else if settled && self.started.unwrap().elapsed() > Duration::from_millis(450) {
            let captures = captures.clone();
            ctx.request_screenshot(move |image| {
                captures.lock().unwrap().insert(name.into(), image);
            });
            self.requested = true;
        }
        false
    }

    fn send_to_mix(
        &mut self,
        ctx: &egui::Context,
        c: &mut Controls,
        settled: bool,
        captures: &Captures,
    ) -> bool {
        let name = if self.stage == 0 { "generate" } else { "mix" };
        if self.requested && captures.lock().unwrap().contains_key(name) {
            if self.stage == 1 {
                return true;
            }
            self.last_capture_at = Some(Instant::now());
            self.stage += 1;
            self.requested = false;
            c.send_to_mix();
        } else if !self.requested
            && settled
            && !c.document_busy()
            && c.session.has_document()
            && (self.stage == 0
                || c.active == crate::controls::DocumentFamily::Mix
                    && c.session.view_state().selected_layer.is_some())
        {
            c.workspace.inspector_open = Some(true);
            let captures = captures.clone();
            ctx.request_screenshot(move |image| {
                captures.lock().unwrap().insert(name.into(), image);
            });
            self.requested = true;
        }
        false
    }

    fn model(
        &mut self,
        ctx: &egui::Context,
        c: &mut Controls,
        settled: bool,
        mesh: &std::path::Path,
        photo: &std::path::Path,
        captures: &Captures,
    ) -> bool {
        let capture = |name: &'static str| {
            let captures = captures.clone();
            ctx.request_screenshot(move |image| {
                captures.lock().unwrap().insert(name.into(), image);
            });
        };
        let has = |name: &str| captures.lock().unwrap().contains_key(name);
        match self.stage {
            0 => {
                c.action(UiAction::Request(CommandRequest::SetWorkspace {
                    mode: WorkspaceMode::Mix,
                }));
                self.stage = 1;
            }
            1 => {
                capture("model-empty");
                self.stage = 2;
            }
            2 if has("model-empty") => {
                c.drop_paths(vec![mesh.into()]);
                self.stage = 3;
            }
            3 if matches!(
                c.workspace.model.bake_status,
                Some(texelith_gpu::mesh_maps::ModelBakeStatus::Ready { .. })
            ) =>
            {
                c.request_layer_photo(LayerPhotoKind::Material, photo.into(), None);
                self.stage = 4;
            }
            4 if settled && let Some((node, mut placement)) = c.selected_model_placement() => {
                placement.projection = Projection::Box {
                    scale: 1.8,
                    rotation: [0.; 3],
                    seam_softness: 0.45,
                };
                c.action(UiAction::Change {
                    address: ParameterAddress {
                        node,
                        parameter: ParameterId::LayerPlacement,
                    },
                    value: ParameterValue::Placement(placement),
                });
                let edge_wear =
                    crate::library::smart::builtin_index("edge-wear").expect("built-in");
                c.insert_builtin_smart(edge_wear, Some(node))
                    .expect("apply Edge wear");
                let child = c
                    .session
                    .view_state()
                    .selected_layer
                    .and_then(|group| {
                        let layer = c.session.layer_document()?.layers.layer(LayerId(group.0))?;
                        match &layer.kind {
                            LayerKind::Group { children } => {
                                children.first().map(|child| child.id.node())
                            }
                            _ => None,
                        }
                    })
                    .expect("Edge wear child layer");
                c.open_mask_view(child);
                c.workspace.library_filter = crate::workspace::library::LibraryFilter::Smart;
                self.stage = 5;
            }
            5 if settled
                && c.thumbnail_generation(MapKind::Albedo)
                    == c.session.snapshot().map(|s| s.generation) =>
            {
                capture("model-textured");
                self.stage = 6;
            }
            6 if has("model-textured") => {
                c.toggle_model_uv();
                self.stage = 7;
            }
            7 if settled => {
                capture("model-uv");
                self.stage = 8;
            }
            8 if has("model-uv") => {
                c.toggle_model_uv();
                c.workspace.mix_mask_view = None;
                c.workspace.mix_mask_item = None;
                c.end_mask_view();
                c.workspace.library_filter = super::library::LibraryFilter::All;
                c.workspace.preview_menu_requested = true;
                self.stage = 9;
            }
            9 if settled => {
                capture("model-preview-menu");
                self.stage = 10;
            }
            10 => return has("model-preview-menu"),
            _ => {}
        }
        false
    }

    fn uv_texture(
        &mut self,
        ctx: &egui::Context,
        c: &mut Controls,
        settled: bool,
        mesh: &std::path::Path,
        captures: &Captures,
    ) -> bool {
        if !c.session.has_document() {
            return false;
        }
        if self.stage == 0 {
            c.close_palette();
            c.preview.split_view = false;
            c.workspace.inspector_open = Some(true);
            c.preview.pending = Some(crate::compare::assets::Load::Mesh(mesh.into()));
            c.action(UiAction::Request(CommandRequest::SetMode {
                mode: ViewMode::ThreeD,
            }));
            c.action(UiAction::Request(CommandRequest::SetWorkspace {
                mode: WorkspaceMode::Tile,
            }));
            self.stage = 1;
            return false;
        }
        if !settled || !matches!(c.session.view_state().mesh, PreviewMesh::Custom(_)) {
            return false;
        }
        if self.stage == 1 && self.started.is_none() {
            c.action(UiAction::Request(CommandRequest::SetCamera {
                camera: Camera {
                    yaw: 0.62,
                    pitch: 0.50,
                    distance: 5.8,
                    target: [0.; 3],
                },
            }));
            self.started = Some(Instant::now());
            return false;
        }
        c.preview.mesh_hint = crate::compare::MeshHint::Dismissed;
        let name = if self.stage == 1 {
            "tileable-model"
        } else {
            "uv-model-tile-panel"
        };
        if captures.lock().unwrap().contains_key(name) {
            if self.stage == 2 {
                return true;
            }
            c.action(UiAction::Request(CommandRequest::SetMaterialIntent {
                intent: MaterialIntent::UvTexture,
            }));
            self.stage = 2;
            self.started = None;
            self.requested = false;
        } else if !self.requested
            && self.started.get_or_insert_with(Instant::now).elapsed() > Duration::from_millis(800)
        {
            let captures = captures.clone();
            ctx.request_screenshot(move |image| {
                captures.lock().unwrap().insert(name.into(), image);
            });
            self.requested = true;
        }
        false
    }

    fn atlas(
        &mut self,
        ctx: &egui::Context,
        c: &mut Controls,
        settled: bool,
        folder: &std::path::Path,
        captures: &Captures,
    ) -> bool {
        if !settled || c.document_busy() {
            return false;
        }
        let Some(node) = c.session.view_state().selected_layer else {
            return false;
        };
        if self.stage == 0 {
            c.action(UiAction::Change {
                address: ParameterAddress {
                    node,
                    parameter: ParameterId::HeightBlend,
                },
                value: ParameterValue::Bool(false),
            });
            c.request_snapshot_material_set(folder)
                .expect("snapshot atlas maps");
            self.stage = 1;
            return false;
        }
        let Some(super::layers::MaterialLayer {
            source: super::layers::MaterialPropertiesSource::Set(maps),
            ..
        }) = super::layers::material_layer(&c.session, node)
        else {
            return false;
        };
        let name = if self.stage == 1 {
            "brick-atlas"
        } else {
            "atlas-region-picker"
        };
        if self.requested && captures.lock().unwrap().contains_key(name) {
            if self.stage == 2 {
                return true;
            }
            self.stage += 1;
            self.requested = false;
            self.started = None;
        } else if self.started.is_none() {
            if self.stage == 1 {
                c.close_palette();
                c.workspace.library_open = Some(false);
                c.workspace.inspector_open = Some(true);
                c.preview.split_view = false;
                c.action(UiAction::Request(CommandRequest::SetMode {
                    mode: ViewMode::TwoD,
                }));
                c.action(UiAction::Request(CommandRequest::SelectMap {
                    map: MapKind::Albedo,
                }));
                c.open_atlas(ctx, node, &maps);
                let region = c
                    .workspace
                    .atlas
                    .take()
                    .expect("decoded atlas sheet")
                    .first_island()
                    .expect("atlas island");
                for (parameter, value) in [
                    (
                        ParameterId::AtlasRegion,
                        ParameterValue::AtlasRegion(Some(region)),
                    ),
                    (
                        ParameterId::LayerPlacement,
                        ParameterValue::Placement(Placement {
                            mode: PlacementMode::Freeform,
                            scale: [2.8, 4.],
                            offset: [-0.007, -1.888],
                            rotation: 23.,
                            ..Default::default()
                        }),
                    ),
                ] {
                    c.action(UiAction::Change {
                        address: ParameterAddress { node, parameter },
                        value,
                    });
                }
            } else {
                c.open_atlas(ctx, node, &maps);
                c.workspace
                    .atlas
                    .as_mut()
                    .expect("decoded atlas sheet")
                    .detect();
            }
            self.started = Some(Instant::now());
        } else if !self.requested && self.started.unwrap().elapsed() > Duration::from_millis(800) {
            let captures = captures.clone();
            ctx.request_screenshot(move |image| {
                captures.lock().unwrap().insert(name.into(), image);
            });
            self.requested = true;
        }
        false
    }

    fn surface_controls(
        &mut self,
        ctx: &egui::Context,
        c: &mut Controls,
        settled: bool,
        image: &std::path::Path,
        captures: &Captures,
        channels: bool,
    ) -> bool {
        if self.stage == 3 {
            return true;
        }
        if !settled || c.document_busy() {
            return false;
        }
        let Some(doc) = c.session().layer_document() else {
            return false;
        };
        if self.stage == 0 {
            let Some(rock) = doc.layers.layers.first() else {
                return false;
            };
            c.action(UiAction::Change {
                address: ParameterAddress {
                    node: rock.id.node(),
                    parameter: ParameterId::HeightBlend,
                },
                value: ParameterValue::Bool(false),
            });
            c.request_layer_photo(LayerPhotoKind::Material, image.to_owned(), None);
            self.stage = 1;
            return false;
        }
        if doc.layers.layers.len() != 2 {
            return false;
        }
        let node = doc.layers.layers[1].id.node();
        let rock = doc.layers.layers[0].id.node();
        let name = match (channels, self.stage) {
            (true, 1) => "material-channels",
            (true, _) => "layer-colour-tags",
            (false, 1) => "placement-tiling",
            (false, _) => "placement-freeform",
        };
        if self.requested && captures.lock().unwrap().contains_key(name) {
            self.requested = false;
            self.started = None;
            self.stage += 1;
        } else if self.started.is_none() {
            c.close_palette();
            c.workspace.library_open = Some(false);
            c.workspace.inspector_open = Some(true);
            c.preview.split_view = true;
            c.preview.revision += 1;
            c.action(UiAction::Request(CommandRequest::SetMesh {
                mesh: PreviewMesh::Plane,
            }));
            c.action(UiAction::Request(CommandRequest::SetMode {
                mode: ViewMode::ThreeD,
            }));
            let placement = Placement {
                mode: if self.stage == 1 {
                    PlacementMode::Tiling
                } else {
                    PlacementMode::Freeform
                },
                scale: [3.; 2],
                rotation: 30.,
                offset: [-0.049038, -1.549038],
                ..Default::default()
            };
            let edit = if channels {
                let mut settings = LayerChannels::default();
                settings.enabled[1] = false;
                settings.albedo.tint = [0.76, 0.85, 1.0];
                settings.albedo.brightness = -0.055;
                for (layer, tag) in [(rock, TagColour::Teal), (node, TagColour::Orange)] {
                    c.action(UiAction::Request(CommandRequest::SetLayerTag {
                        node: layer,
                        tag: Some(tag),
                    }));
                }
                ctx.data_mut(|d| {
                    d.insert_temp(
                        egui::Id::unique((node, "open-channel-section")),
                        self.stage == 1,
                    )
                });
                (
                    ParameterId::LayerChannels,
                    ParameterValue::LayerChannels(settings),
                )
            } else {
                (
                    ParameterId::LayerPlacement,
                    ParameterValue::Placement(placement),
                )
            };
            for (parameter, value) in [
                (ParameterId::HeightBlend, ParameterValue::Bool(channels)),
                edit,
            ] {
                c.action(UiAction::Change {
                    address: ParameterAddress { node, parameter },
                    value,
                });
            }
            self.started = Some(Instant::now());
        } else if !self.requested
            && self
                .started
                .is_some_and(|t| t.elapsed() > Duration::from_millis(800))
        {
            let captures = captures.clone();
            ctx.request_screenshot(move |image| {
                captures.lock().unwrap().insert(name.into(), image);
            });
            self.requested = true;
        }
        false
    }

    fn procedural_surface(
        &mut self,
        ctx: &egui::Context,
        c: &mut Controls,
        settled: bool,
        source: crate::startup::SnapshotSurface,
        captures: &Captures,
    ) -> bool {
        let liquid = source == crate::startup::SnapshotSurface::Liquid;
        let name = if liquid { "brick-liquid" } else { "rock-noise" };
        if self.requested {
            return captures.lock().unwrap().contains_key(name);
        }
        if !settled || c.document_busy() {
            return false;
        }
        if self.started.is_none() {
            let Some(base) = c.session.view_state().selected_layer else {
                return false;
            };
            c.close_palette();
            c.workspace.library_open = Some(false);
            c.workspace.inspector_open = Some(true);
            let change = |c: &mut Controls, node, parameter, value| {
                c.action(UiAction::Change {
                    address: ParameterAddress { node, parameter },
                    value,
                });
            };
            change(
                c,
                base,
                ParameterId::HeightBlend,
                ParameterValue::Bool(false),
            );
            if liquid {
                // This brick photo has light mortar. Invert its luminance relief
                // so that the joints sit below the faces of the darker bricks.
                if let Some(LayerKind::Material {
                    source: SurfaceSource::Generated { generator, .. },
                    ..
                }) = c
                    .session
                    .layer_document()
                    .and_then(|doc| doc.layers.layer(LayerId(base.0)))
                    .map(|layer| &layer.kind)
                {
                    let bands = generator.bands.id;
                    change(
                        c,
                        bands,
                        ParameterId::BandWeights,
                        ParameterValue::FloatVector(vec![0., -0.5, -1.]),
                    );
                    change(
                        c,
                        bands,
                        ParameterId::CoarseWeight,
                        ParameterValue::Float(-1.),
                    );
                }
            }
            let entry = if liquid {
                super::library::LibraryDrag::Liquid
            } else {
                super::library::LibraryDrag::Noise
            };
            c.add_library_entry(entry, None);
            let node = c
                .session
                .view_state()
                .selected_layer
                .expect("procedural layer");
            if liquid {
                change(
                    c,
                    node,
                    ParameterId::LiquidSurface,
                    ParameterValue::Liquid(LiquidSurface {
                        level: 0.76,
                        ..Default::default()
                    }),
                );
                // Light the joints from the reflection angle of the flat water.
                c.action(UiAction::Request(CommandRequest::SetLight {
                    light: Light {
                        direction: [-0.42, -1.02, 1.0],
                        intensity: 1.25,
                        ..Default::default()
                    },
                }));
            } else {
                change(
                    c,
                    node,
                    ParameterId::HeightBlend,
                    ParameterValue::Bool(false),
                );
                change(
                    c,
                    node,
                    ParameterId::LayerOpacity,
                    ParameterValue::Float(0.48),
                );
                change(
                    c,
                    node,
                    ParameterId::NoiseSurface,
                    ParameterValue::Noise(NoiseSurface {
                        kind: NoiseKind::Worley,
                        scale: 13,
                        contrast: 1.6,
                        colour_a: [0.008, 0.006, 0.004],
                        colour_b: [0.14, 0.115, 0.09],
                        ..Default::default()
                    }),
                );
            }
            c.action(UiAction::Request(CommandRequest::SelectMap {
                map: MapKind::Albedo,
            }));
            c.action(UiAction::Request(CommandRequest::SetMesh {
                mesh: PreviewMesh::Plane,
            }));
            c.action(UiAction::Request(CommandRequest::SetMode {
                mode: ViewMode::ThreeD,
            }));
            c.preview.split_view = true;
            c.preview.revision += 1;
            self.started = Some(Instant::now());
        } else if self
            .started
            .is_some_and(|t| t.elapsed() > Duration::from_millis(800))
        {
            let captures = captures.clone();
            ctx.request_screenshot(move |image| {
                captures.lock().unwrap().insert(name.into(), image);
            });
            self.requested = true;
        }
        false
    }

    fn weathering(
        &mut self,
        ctx: &egui::Context,
        c: &mut Controls,
        settled: bool,
        captures: &Captures,
    ) -> bool {
        let Some(&name) =
            ["weathering-mask", "weathering-albedo", "position-gradient"].get(self.stage)
        else {
            return true;
        };
        if self.requested && captures.lock().unwrap().contains_key(name) {
            self.stage += 1;
            self.requested = false;
            self.started = None;
            return false;
        }
        if !settled || c.batch_interactive_import.is_some() || c.session().snapshot().is_none() {
            return false;
        }
        if self.started.is_none() {
            let component = |source| MaskItemKind::Component {
                source,
                op: MaskOp::Normal,
                opacity: 1.0,
            };
            if self.stage == 0 {
                c.close_palette();
                c.workspace.library_open = Some(false);
                c.workspace.inspector_open = Some(true);
                c.action(UiAction::Request(CommandRequest::SetWorkspace {
                    mode: WorkspaceMode::Mix,
                }));
                let rock = c.session().view_state().selected_layer.expect("rock layer");
                // Use the full rock photo and relief over Mix's neutral base.
                c.action(UiAction::Change {
                    address: ParameterAddress {
                        node: rock,
                        parameter: ParameterId::HeightBlend,
                    },
                    value: ParameterValue::Bool(false),
                });
                c.action(UiAction::Request(CommandRequest::AddMaterialSolid {
                    values: SolidValues {
                        albedo: [0.032, 0.024, 0.015],
                        roughness: 0.88,
                        ..Default::default()
                    },
                }));
                let node = c
                    .session()
                    .view_state()
                    .selected_layer
                    .expect("grime layer");
                c.action(UiAction::Change {
                    address: ParameterAddress {
                        node,
                        parameter: ParameterId::HeightBlend,
                    },
                    value: ParameterValue::Bool(false),
                });
                for (index, kind) in [
                    component(MaskComponent::AmbientOcclusion { detail: 0.45 }),
                    MaskItemKind::Modifier(MaskModifier::GradientRemap {
                        stops: vec![
                            GradientStop::new(0.0, 0.0),
                            GradientStop::new(0.5, 1.0),
                            GradientStop::new(1.0, 0.0),
                        ],
                    }),
                    MaskItemKind::Modifier(MaskModifier::Distort {
                        strength: 0.018,
                        scale: 18,
                        seed: 7,
                        kind: NoiseKind::Perlin,
                    }),
                ]
                .into_iter()
                .enumerate()
                {
                    c.action(UiAction::Request(CommandRequest::EditMaskItem {
                        node,
                        edit: MaskItemEdit::Add {
                            id: index as u64 + 1,
                            index,
                            kind,
                        },
                    }));
                }
                c.workspace.mix_mask_view = Some(node);
                c.workspace.mix_mask_item = Some(2);
                c.action(UiAction::Request(CommandRequest::SetMode {
                    mode: ViewMode::TwoD,
                }));
                c.action(UiAction::Request(CommandRequest::SelectMap {
                    map: MapKind::Albedo,
                }));
            }
            let node = c
                .session()
                .view_state()
                .selected_layer
                .expect("grime layer");
            if self.stage == 2 {
                for id in [3, 2] {
                    c.action(UiAction::Request(CommandRequest::EditMaskItem {
                        node,
                        edit: MaskItemEdit::Remove { id },
                    }));
                }
                c.action(UiAction::Request(CommandRequest::EditMaskItem {
                    node,
                    edit: MaskItemEdit::Set {
                        id: 1,
                        gesture: None,
                        kind: component(MaskComponent::PositionGradient {
                            angle: 35.0,
                            offset: 0.0,
                            softness: 0.75,
                            mirror: false,
                        }),
                    },
                }));
                c.workspace.mix_mask_item = Some(1);
            }
            if self.stage == 1 {
                c.end_mask_view();
            } else {
                let snapshot = c.session().snapshot().expect("weathering snapshot");
                let mask =
                    super::layers::layer_mask(&snapshot.graph, node).expect("weathering mask");
                c.select_mask_view(mask);
            }
            self.started = Some(Instant::now());
        } else if !self.requested
            && self
                .started
                .is_some_and(|started| started.elapsed() > Duration::from_millis(800))
        {
            let captures = captures.clone();
            ctx.request_screenshot(move |image| {
                captures.lock().unwrap().insert(name.into(), image);
            });
            self.requested = true;
        }
        false
    }

    fn flatten(
        &mut self,
        ctx: &egui::Context,
        c: &mut Controls,
        settled: bool,
        captures: &Captures,
    ) -> bool {
        let Some(&name) = [
            "flatten-group-before",
            "flatten-group-after",
            "mask-preset-menu",
        ]
        .get(self.stage) else {
            return true;
        };
        if self.requested && captures.lock().unwrap().contains_key(name) {
            self.stage += 1;
            self.started = None;
            self.requested = false;
            return false;
        }
        if self.started.is_none() {
            match self.stage {
                0 => {
                    c.close_palette();
                    c.start_mix(Default::default(), 1024);
                    c.workspace.library_open = Some(false);
                    c.workspace.inspector_open = Some(true);
                    c.action(UiAction::Request(CommandRequest::AddMaterialNoise {
                        values: Default::default(),
                    }));
                    let noise = c.session().view_state().selected_layer.unwrap();
                    c.action(UiAction::Change {
                        address: ParameterAddress {
                            node: noise,
                            parameter: ParameterId::HeightBlend,
                        },
                        value: ParameterValue::Bool(false),
                    });
                    c.action(UiAction::Request(CommandRequest::GroupLayers {
                        nodes: vec![noise],
                    }));
                    let group = c.session.layer_document().unwrap().layers.layers[0]
                        .id
                        .node();
                    c.action(UiAction::Request(CommandRequest::SelectLayer {
                        node: Some(group),
                    }));
                    c.action(UiAction::Request(CommandRequest::SetMode {
                        mode: ViewMode::TwoD,
                    }));
                    c.action(UiAction::Request(CommandRequest::SelectMap {
                        map: MapKind::Albedo,
                    }));
                }
                1 => {
                    let group = c.session.layer_document().unwrap().layers.layers[0]
                        .id
                        .node();
                    if c.document_busy() {
                        return false;
                    }
                    c.request_flatten(Some(group), c.flatten_layer_name(group));
                }
                _ => {
                    let node = c.session().view_state().selected_layer.unwrap();
                    c.add_mask_and_open(node);
                    egui::Popup::open_id(ctx, egui::Id::unique("mask-preset-menu"));
                }
            }
            self.started = Some(Instant::now());
            return false;
        }
        if self.stage == 1
            && !c
                .session
                .layer_document()
                .is_some_and(|d| d.layers.layers[0].provenance().is_some())
        {
            if !c.document_busy() && !c.message.is_empty() {
                panic!("flatten snapshot failed: {}", c.message);
            }
            return false;
        }
        if !self.requested
            && settled
            && !c.document_busy()
            && self.started.unwrap().elapsed() > Duration::from_secs(1)
        {
            let captures = captures.clone();
            ctx.request_screenshot(move |image| {
                captures.lock().unwrap().insert(name.into(), image);
            });
            self.requested = true;
        }
        false
    }

    fn linked_masks(
        &mut self,
        ctx: &egui::Context,
        c: &mut Controls,
        settled: bool,
        image: &std::path::Path,
        captures: &Captures,
    ) -> bool {
        if self.stage == 2 {
            return true;
        }
        let name = ["image-mask", "layer-coverage-mask"][self.stage];
        if self.requested && captures.lock().unwrap().contains_key(name) {
            self.stage += 1;
            self.requested = false;
            self.started = None;
            if self.stage == 1 {
                let node = c.session().view_state().selected_layer.unwrap();
                c.action(UiAction::Request(CommandRequest::RemoveLayer { node }));
                c.request_layer_photo(LayerPhotoKind::Material, image.to_owned(), None);
            }
            return false;
        }
        if !settled || c.batch_interactive_import.is_some() || c.session().snapshot().is_none() {
            return false;
        }
        if self.started.is_none() {
            let wood = c.session().view_state().selected_layer;
            if self.stage == 1 {
                let wood = wood.expect("wood layer");
                c.action(UiAction::Change {
                    address: ParameterAddress {
                        node: wood,
                        parameter: ParameterId::LayerOpacity,
                    },
                    value: ParameterValue::Float(0.55),
                });
                // A partial wood coverage, so the green layer visibly follows it.
                for (id, kind) in [
                    MaskItemKind::Component {
                        source: MaskComponent::Noise {
                            kind: NoiseKind::Perlin,
                            scale: 3,
                            octaves: 3,
                            seed: 7,
                        },
                        op: MaskOp::Normal,
                        opacity: 1.0,
                    },
                    MaskItemKind::Modifier(MaskModifier::Levels {
                        low: 0.45,
                        high: 0.55,
                    }),
                ]
                .into_iter()
                .enumerate()
                {
                    c.action(UiAction::Request(CommandRequest::EditMaskItem {
                        node: wood,
                        edit: MaskItemEdit::Add {
                            id: id as u64 + 1,
                            index: id,
                            kind,
                        },
                    }));
                }
            }
            c.close_palette();
            c.action(UiAction::Request(CommandRequest::SetWorkspace {
                mode: WorkspaceMode::Mix,
            }));
            c.workspace.library_open = Some(false);
            c.workspace.inspector_open = Some(true);
            c.action(UiAction::Request(CommandRequest::AddMaterialSolid {
                values: SolidValues {
                    albedo: [0.08, 0.50, 0.035],
                    ..Default::default()
                },
            }));
            let node = c.session().view_state().selected_layer.unwrap();
            c.action(UiAction::Change {
                address: ParameterAddress {
                    node,
                    parameter: ParameterId::HeightBlend,
                },
                value: ParameterValue::Bool(false),
            });
            if self.stage == 0 {
                c.request_mask_image(node, None, image.to_owned());
            } else {
                c.action(UiAction::Request(CommandRequest::EditMaskItem {
                    node,
                    edit: MaskItemEdit::Add {
                        id: 1,
                        index: 0,
                        kind: MaskItemKind::Component {
                            source: MaskComponent::Layer {
                                layer: LayerId(wood.expect("wood source layer").0),
                                channel: LayerMaskChannel::Coverage,
                            },
                            op: MaskOp::Normal,
                            opacity: 1.0,
                        },
                    },
                }));
            }
            c.workspace.mix_mask_view = Some(node);
            c.workspace.mix_mask_item = Some(1);
            c.action(UiAction::Request(CommandRequest::SelectMap {
                map: MapKind::Albedo,
            }));
            c.action(UiAction::Request(CommandRequest::SetMode {
                mode: ViewMode::TwoD,
            }));
            self.started = Some(Instant::now());
        } else if c.workspace.mix_mask_view.is_none() {
            c.workspace.mix_mask_view = c.session().view_state().selected_layer;
            c.workspace.mix_mask_item = Some(1);
        } else if !self.requested
            && self
                .started
                .is_some_and(|t| t.elapsed() > Duration::from_millis(800))
        {
            let captures = captures.clone();
            ctx.request_screenshot(move |image| {
                captures.lock().unwrap().insert(name.into(), image);
            });
            self.requested = true;
        }
        false
    }
}

/// The layer's mask as three items: Cavities, Noise (Perlin) multiplied at 70%,
/// then Levels.
fn snapshot_mask_stack(c: &mut Controls, layer: NodeId) {
    let existing: Vec<u64> = c
        .session()
        .layer_document()
        .and_then(|document| document.layers.layer(LayerId(layer.0)))
        .and_then(|owner| owner.mask.as_ref())
        .map(|mask| mask.items.iter().map(|item| item.id).collect())
        .unwrap_or_default();
    let mut id = existing.iter().max().map_or(1, |max| max + 1);
    for removed in existing {
        c.action(UiAction::Request(CommandRequest::EditMaskItem {
            node: layer,
            edit: MaskItemEdit::Remove { id: removed },
        }));
    }
    let component = |source, op, opacity| MaskItemKind::Component {
        source,
        op,
        opacity,
    };
    for (index, kind) in [
        component(
            MaskComponent::Curvature {
                mode: CurvatureMode::Cavities,
                detail: 0.5,
            },
            MaskOp::Normal,
            1.,
        ),
        component(
            MaskComponent::Noise {
                kind: NoiseKind::Perlin,
                scale: 8,
                octaves: 3,
                seed: 1,
            },
            MaskOp::Multiply,
            0.7,
        ),
        MaskItemKind::Modifier(MaskModifier::Levels {
            low: 0.2,
            high: 0.8,
        }),
    ]
    .into_iter()
    .enumerate()
    {
        c.action(UiAction::Request(CommandRequest::EditMaskItem {
            node: layer,
            edit: MaskItemEdit::Add { id, index, kind },
        }));
        id += 1;
    }
}

fn paint_moss(c: &mut Controls) {
    c.inspectors.paint = PaintSettings {
        color: [0x5a, 0x7d, 0x2a].map(egui::ecolor::linear_f32_from_gamma_u8),
        hex: "#5a7d2a".into(),
        color_on: true,
        ..Default::default()
    };
    c.set_brush(Brush {
        radius: 0.085,
        hardness: 0.25,
        opacity: 0.72,
        mode: MaskMode::Replace,
    })
    .expect("gallery brush settings are valid");

    c.paint_at([0.32, 0.34], PaintPhase::Begin);
    for uv in [[0.39, 0.30], [0.46, 0.29], [0.53, 0.31], [0.59, 0.36]] {
        c.paint_at(uv, PaintPhase::Append);
    }
    c.paint_at([0.59, 0.36], PaintPhase::End);
}
