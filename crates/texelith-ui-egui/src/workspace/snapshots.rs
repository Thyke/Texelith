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

type Config = crate::startup::Config;

#[derive(Clone, Copy)]
enum ScenarioKind {
    Studio,
    PanelCleanup,
    SendToMix,
    Model,
    Displacement,
    MixBase,
    LibraryMenu,
    Painting,
    MixStart,
    PanelClicks,
    LayerTools,
    Viewport,
    UvTexture,
    Flatten,
    Atlas,
    LinkedMasks,
    ProceduralSurface,
    Weathering,
    Placement,
    Channels,
    BlendModes,
    Gallery,
}

struct Scenario {
    steps: Vec<ScenarioKind>,
}

type ScenarioFlag = (fn(&Config) -> bool, ScenarioKind, usize);

impl Scenario {
    fn from_config(config: &Config) -> Self {
        use ScenarioKind::*;
        // In precedence order, matching the CLI selectors for the Studio harness.
        const FLAGS: &[ScenarioFlag] = &[
            (|c| c.gallery_snapshots.is_some(), Gallery, GALLERY.len()), // --gallery-snapshots
            (|c| c.panel_cleanup_snapshots, PanelCleanup, 6), // --panel-cleanup-snapshots
            (|c| c.send_snapshots, SendToMix, 2),             // --send-to-mix-snapshots
            (|c| c.mix_base_snapshots, MixBase, 5),           // --mix-base-snapshots
            (|c| c.library_menu_snapshots, LibraryMenu, 3),   // --library-menu-snapshots
            (|c| c.painting_snapshots, Painting, 4),          // --painting-snapshots
            (|c| c.mix_start_snapshots, MixStart, 6),         // --mix-start-snapshots
            (|c| c.panel_click_snapshots, PanelClicks, 6),    // --panel-click-snapshots
            (|c| c.layer_tools_snapshots, LayerTools, 6),     // --layer-tools-snapshots
            (|c| c.viewport_snapshots, Viewport, 9),          // --viewport-snapshots
            (|c| c.snapshot_displacement.is_some(), Displacement, 8), // --snapshot-displacement
            (
                |c| c.snapshot_model.is_some() && c.input.is_some(),
                Model,
                7,
            ), // --snapshot-model
            (|c| c.snapshot_uv_mesh.is_some(), UvTexture, 3), // --snapshot-uv-mesh
            (|c| c.snapshot_flatten, Flatten, 3),             // --snapshot-flatten
            (|c| c.snapshot_atlas.is_some(), Atlas, 3),       // --snapshot-atlas
            (|c| c.snapshot_mask_image.is_some(), LinkedMasks, 2), // --snapshot-mask-image
            (|c| c.snapshot_surface.is_some(), ProceduralSurface, 1), // --snapshot-liquid / --snapshot-noise
            (|c| c.snapshot_weathering, Weathering, 3),               // --snapshot-weathering
            (|c| c.snapshot_placement.is_some(), Placement, 3),       // --snapshot-placement
            (|c| c.snapshot_channels.is_some(), Channels, 3),         // --snapshot-channels
            (|c| c.snapshot_blend_modes, BlendModes, 6),              // --snapshot-blend-modes
        ];
        let (kind, count) = FLAGS
            .iter()
            .find(|(enabled, _, _)| enabled(config))
            .map(|(_, kind, count)| (*kind, *count))
            .unwrap_or_else(|| {
                (
                    Studio,
                    studio_state_count(config)
                        * if config.studio_snapshot_size.is_some() {
                            1
                        } else {
                            3
                        },
                )
            });
        Self {
            steps: vec![kind; count],
        }
    }
}

fn studio_state_count(config: &Config) -> usize {
    let smart_only = config.snapshot_smart.is_some()
        && config.snapshot_decal.is_none()
        && config.snapshot_material.is_none()
        && !config.studio_resize_smoke;
    if config.mix_snapshots {
        3
    } else if smart_only || config.input.is_none() {
        1
    } else {
        4 + crate::material_ui::MAPS.len()
            + if config.readme_snapshots {
                8 + usize::from(config.snapshot_decal.is_some())
                    + usize::from(config.snapshot_material.is_some())
                    + 6 * usize::from(config.snapshot_mask)
                    + usize::from(config.snapshot_smart.is_some())
            } else {
                1
            }
    }
}

enum StepResult {
    Pending,
    Advance,
    Complete,
}

impl StepResult {
    fn finishing(complete: bool) -> Self {
        if complete {
            Self::Complete
        } else {
            Self::Pending
        }
    }
}

#[derive(Default)]
struct StepProgress {
    started: Option<Instant>,
    requested: bool,
}

#[derive(Default)]
pub(crate) struct Driver {
    stage: usize,
    scenario: Option<Scenario>,
    step: StepProgress,
    pub(crate) last_capture_at: Option<Instant>,
    probe_width: Option<u32>,
    held_since_frame: Option<u64>,
    library_input: std::collections::VecDeque<egui::Event>,
    /// Progress inside one scripted stage that needs several inputs.
    sub_step: usize,
    /// Checks of the panel click scenario that failed, reported at the end.
    failures: Vec<String>,
    /// A target's rect from the previous frame, to act once it stops moving.
    held_rect: Option<egui::Rect>,
}

impl Driver {
    #[cfg(feature = "harness")]
    pub(crate) fn inject_input(&mut self, input: &mut egui::RawInput) {
        if let Some(event) = self.library_input.pop_front() {
            input.events.push(event);
        }
    }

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
        } else if self.step.started.is_some() {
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
        let Some(kind) = self
            .scenario
            .get_or_insert_with(|| Scenario::from_config(config))
            .steps
            .get(self.stage)
            .copied()
        else {
            return true;
        };
        use ScenarioKind::*;
        if matches!(
            kind,
            Model
                | Displacement
                | MixBase
                | Painting
                | MixStart
                | PanelClicks
                | LayerTools
                | Viewport
        ) && self.stage == 0
            && let Some([width, height]) = config.studio_snapshot_size
        {
            let desired = egui::vec2(width as f32, height as f32) / ctx.pixels_per_point();
            if (ctx.content_rect().size() - desired).abs().max_elem() > 1. {
                ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(desired));
                return false;
            }
        }
        let result = match kind {
            Studio => self.studio(ctx, c, settled, config, captures),
            PanelCleanup => self.panel_cleanup(ctx, c, settled, config, captures),
            SendToMix => self.send_to_mix(ctx, c, settled, captures),
            Displacement => self.displacement(ctx, c, settled, config, captures),
            MixBase => self.mix_base(ctx, c, settled, config, captures),
            LibraryMenu => self.library_menu(ctx, c, settled, captures),
            Painting => self.painting(ctx, c, settled, config, captures),
            MixStart => self.mix_start(ctx, c, settled, config, captures),
            PanelClicks => self.panel_clicks(ctx, c, settled, captures),
            LayerTools => self.layer_tools(ctx, c, settled, config, captures),
            Viewport => self.viewport(ctx, c, settled, config, captures),
            Model => self.model(
                ctx,
                c,
                settled,
                config.snapshot_model.as_deref().unwrap(),
                config.input.as_deref().unwrap(),
                captures,
            ),
            UvTexture => self.uv_texture(
                ctx,
                c,
                settled,
                config.snapshot_uv_mesh.as_deref().unwrap(),
                captures,
            ),
            Flatten => self.flatten(ctx, c, settled, captures),
            Atlas => self.atlas(
                ctx,
                c,
                settled,
                config.snapshot_atlas.as_deref().unwrap(),
                captures,
            ),
            LinkedMasks => self.linked_masks(
                ctx,
                c,
                settled,
                config.snapshot_mask_image.as_deref().unwrap(),
                captures,
            ),
            ProceduralSurface => {
                self.procedural_surface(ctx, c, settled, config.snapshot_surface.unwrap(), captures)
            }
            Weathering => self.weathering(ctx, c, settled, captures),
            Placement => self.surface_controls(
                ctx,
                c,
                settled,
                config.snapshot_placement.as_deref().unwrap(),
                captures,
                false,
            ),
            Channels => self.surface_controls(
                ctx,
                c,
                settled,
                config.snapshot_channels.as_deref().unwrap(),
                captures,
                true,
            ),
            BlendModes => self.blend_modes(ctx, c, settled, captures),
            Gallery => self.gallery(ctx, c, settled, config, captures),
        };
        match result {
            StepResult::Pending => false,
            StepResult::Advance => {
                self.stage += 1;
                self.step = StepProgress::default();
                false
            }
            StepResult::Complete => true,
        }
    }

    fn library_menu(
        &mut self,
        ctx: &egui::Context,
        c: &mut Controls,
        settled: bool,
        captures: &Captures,
    ) -> StepResult {
        let name = [
            "library-own-item",
            "library-delete-confirm",
            "library-external-item",
        ][self.stage];
        if self.capture_complete(captures, name) {
            return StepResult::Advance;
        }
        if c.library.default_folder.is_none() {
            use std::{fs, path::PathBuf};
            let root = crate::test_support::unique_directory(
                &PathBuf::from("target"),
                "library-menu-fixture",
            )
            .expect("snapshot fixture directory");
            let own = root.join("Library");
            let external = root.join("External/Basalt");
            fs::create_dir_all(&own).expect("test library");
            fs::create_dir_all(&external).expect("test PBR set");
            fs::write(own.join("Weathered Brick.texelith"), r#"{"assets":[]}"#)
                .expect("test project tile");
            for (path, color) in [
                (
                    own.join("Weathered Brick.texelith.thumb.png"),
                    [156, 78, 52],
                ),
                (external.join("basalt_2K_Albedo.png"), [70, 76, 82]),
                (external.join("basalt_2K_Roughness.png"), [174, 174, 174]),
                (external.join("basalt_2K_Opacity.png"), [255, 255, 255]),
                (external.join("basalt_2K_Normal.png"), [128, 128, 255]),
                (external.join("basalt_Preview.png"), [80, 87, 94]),
            ] {
                let image = egui::ColorImage::filled(
                    [16, 16],
                    egui::Color32::from_rgb(color[0], color[1], color[2]),
                );
                crate::library::write_thumbnail(&path, &image).expect("synthetic thumbnail");
            }
            c.library.default_folder = Some(crate::library::normal_path(&own));
            c.add_library_folder(root.join("External"));
            c.start_screen = false;
            c.start_mix(Some(Default::default()), 2048);
            c.workspace.library_filter = super::LibraryFilter::Materials;
            return StepResult::Pending;
        }
        if self.step.started.is_none() {
            let click = match self.stage {
                0 => c
                    .workspace
                    .layout
                    .library_items
                    .first()
                    .map(|r| (r.center(), egui::PointerButton::Secondary)),
                1 => c
                    .library
                    .delete_button
                    .map(|r| (r.center(), egui::PointerButton::Primary)),
                _ => c
                    .workspace
                    .layout
                    .library_items
                    .get(1)
                    .map(|r| (r.center(), egui::PointerButton::Secondary)),
            };
            if let Some((pos, button)) = click {
                if self.stage == 2 {
                    self.library_input.push_back(egui::Event::Key {
                        key: egui::Key::Escape,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: egui::Modifiers::NONE,
                    });
                    self.library_input.push_back(egui::Event::Key {
                        key: egui::Key::Escape,
                        physical_key: None,
                        pressed: false,
                        repeat: false,
                        modifiers: egui::Modifiers::NONE,
                    });
                }
                self.library_input.push_back(egui::Event::PointerMoved(pos));
                self.library_input.extend([true, false].map(|pressed| {
                    egui::Event::PointerButton {
                        pos,
                        button,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    }
                }));
                self.step.started = Some(Instant::now());
            }
        } else if settled
            && self.library_input.is_empty()
            && !self.step.requested
            && self.step.started.unwrap().elapsed() > Duration::from_millis(500)
        {
            self.request_capture(ctx, captures, name);
        }
        StepResult::Pending
    }

    fn request_capture(
        &mut self,
        ctx: &egui::Context,
        captures: &Captures,
        name: impl Into<String>,
    ) {
        let captures = captures.clone();
        let name = name.into();
        ctx.request_screenshot(move |image| {
            captures.lock().unwrap().insert(name, image);
        });
        self.step.requested = true;
    }

    fn capture_complete(&self, captures: &Captures, name: &str) -> bool {
        self.step.requested && captures.lock().unwrap().contains_key(name)
    }

    fn capture_when(
        &mut self,
        ctx: &egui::Context,
        captures: &Captures,
        name: &str,
        ready: bool,
    ) -> bool {
        if !self.step.requested && ready {
            self.request_capture(ctx, captures, name);
        }
        self.capture_complete(captures, name)
    }

    fn studio(
        &mut self,
        ctx: &egui::Context,
        c: &mut Controls,
        settled: bool,
        config: &Config,
        captures: &Captures,
    ) -> StepResult {
        let material = config.input.is_some();
        let requested_size = config.studio_snapshot_size;
        let map_states = 4 + crate::material_ui::MAPS.len();
        let states = studio_state_count(config);
        // A 3D capture needs a settled viewport render at the current extent.
        // Finish the resize probe in the initial 2D state before taking any
        // of the 19 captures or switching to a size-dependent material view.
        if config.studio_resize_smoke
            && self.step.started.is_some()
            && self.held_since_frame.is_none()
        {
            return StepResult::Pending;
        }
        if material && c.session().snapshot().is_none() {
            return StepResult::Pending;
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
            return StepResult::Pending;
        }
        if c.batch.interactive_import.is_some() && self.step.started.is_none() {
            return StepResult::Pending;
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
            && self.step.started.is_none()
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
            return StepResult::Pending;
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
        if self.step.started.is_none() {
            eprintln!("Starting snapshot {name}");
            if config.readme_snapshots && self.stage == 0 {
                c.export.options.destination = r"C:\Textures\Texelith".into();
                c.export.options.material_name = match config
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
                    let output = snapshot
                        .graph
                        .layer_mask_output(layer)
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
                        c.workspace.mix.mask_view = mix_mask_view.then_some(layer);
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
            self.step.started = Some(Instant::now());
        } else if self.step.requested {
            if self.capture_complete(captures, &name) {
                self.last_capture_at = Some(Instant::now());
                // The last Mix capture removes the layer the earlier ones share.
                let keep_layer = config.snapshot_mask
                    && (material_photo.is_some() || (mask_stage && !mix_blend));
                if mix_stage {
                    c.workspace.library_open = None;
                    c.workspace.mix.mask_view = None;
                    c.blend_view = None;
                }
                if paint
                    && !keep_layer
                    && let Some(node) = c.session().view_state().selected_layer
                {
                    c.action(UiAction::Request(CommandRequest::RemoveLayer { node }));
                    c.set_brush_enabled(false);
                }
                return StepResult::Advance;
            }
        } else if (decal.is_none() || c.selected_decal())
            && (material_photo.is_none() || c.selected_material_layer())
            && (!(material || (config.mix_snapshots && state == 1))
                || (settled && c.map_thumbnails_current()))
            && self.step.started.unwrap().elapsed() > Duration::from_millis(800)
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
            self.request_capture(ctx, captures, name);
        }
        StepResult::Pending
    }

    fn panel_cleanup(
        &mut self,
        ctx: &egui::Context,
        c: &mut Controls,
        settled: bool,
        config: &crate::startup::Config,
        captures: &Captures,
    ) -> StepResult {
        let names = [
            "mix-properties-height-off",
            "mix-properties-height-on",
            "export-default",
            "export-customise-packing",
            "library-smart-materials",
            "layers-rename-duplicate",
        ];
        let Some(&name) = names.get(self.stage) else {
            return StepResult::Complete;
        };
        let desired = egui::vec2(1920., 1080.) / ctx.pixels_per_point();
        if (ctx.content_rect().size() - desired).abs().max_elem() > 1. {
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(desired));
            return StepResult::Pending;
        }
        if c.active == crate::controls::DocumentFamily::Material {
            c.activate_document(crate::controls::DocumentFamily::Mix);
            c.request_layer_photo(
                LayerPhotoKind::Material,
                config.input.clone().expect("snapshot reference photo"),
                None,
            );
            return StepResult::Pending;
        }
        let Some(node) = c.session.view_state().selected_layer else {
            return StepResult::Pending;
        };
        if self.step.started.is_none() {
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
                    c.export.packing.advanced = self.stage == 3;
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
                c.export.packing.advanced = false;
                c.workspace.library_open = Some(true);
                c.workspace.library_filter = super::library::LibraryFilter::Smart;
            }
            self.step.started = Some(Instant::now());
        } else if self.step.requested {
            if self.capture_complete(captures, name) {
                return StepResult::Advance;
            }
        } else if settled && self.step.started.unwrap().elapsed() > Duration::from_millis(450) {
            self.request_capture(ctx, captures, name);
        }
        StepResult::Pending
    }

    fn send_to_mix(
        &mut self,
        ctx: &egui::Context,
        c: &mut Controls,
        settled: bool,
        captures: &Captures,
    ) -> StepResult {
        let name = if self.stage == 0 { "generate" } else { "mix" };
        if self.capture_complete(captures, name) {
            if self.stage == 1 {
                return StepResult::Complete;
            }
            self.last_capture_at = Some(Instant::now());
            c.send_to_mix();
            return StepResult::Advance;
        } else if !self.step.requested
            && settled
            && !c.document_busy()
            && c.session.has_document()
            && (self.stage == 0
                || c.active == crate::controls::DocumentFamily::Mix
                    && c.session.view_state().selected_layer.is_some())
        {
            c.workspace.inspector_open = Some(true);
            self.request_capture(ctx, captures, name);
        }
        StepResult::Pending
    }

    fn model(
        &mut self,
        ctx: &egui::Context,
        c: &mut Controls,
        settled: bool,
        mesh: &std::path::Path,
        photo: &std::path::Path,
        captures: &Captures,
    ) -> StepResult {
        match self.stage {
            0 => {
                c.action(UiAction::Request(CommandRequest::SetWorkspace {
                    mode: WorkspaceMode::Mix,
                }));
                return StepResult::Advance;
            }
            1 => {
                if self.capture_when(ctx, captures, "model-empty", true) {
                    c.drop_paths(vec![mesh.into()]);
                    return StepResult::Advance;
                }
            }
            2 if matches!(
                c.workspace.mix.model.bake_status,
                Some(texelith_gpu::mesh_maps::ModelBakeStatus::Ready { .. })
            ) =>
            {
                c.request_layer_photo(LayerPhotoKind::Material, photo.into(), None);
                return StepResult::Advance;
            }
            3 if settled && let Some((node, mut placement)) = c.selected_model_placement() => {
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
                return StepResult::Advance;
            }
            4 => {
                let ready = settled
                    && c.thumbnail_generation(MapKind::Albedo)
                        == c.session.snapshot().map(|s| s.generation);
                if self.capture_when(ctx, captures, "model-textured", ready) {
                    c.toggle_model_uv();
                    return StepResult::Advance;
                }
            }
            5 => {
                if self.capture_when(ctx, captures, "model-uv", settled) {
                    c.toggle_model_uv();
                    c.workspace.mix.mask_view = None;
                    c.workspace.mix.mask_item = None;
                    c.end_mask_view();
                    c.workspace.library_filter = super::library::LibraryFilter::All;
                    c.workspace.preview_menu_requested = true;
                    return StepResult::Advance;
                }
            }
            6 => {
                return StepResult::finishing(self.capture_when(
                    ctx,
                    captures,
                    "model-preview-menu",
                    settled,
                ));
            }
            _ => {}
        }
        StepResult::Pending
    }

    fn mix_base(
        &mut self,
        ctx: &egui::Context,
        c: &mut Controls,
        settled: bool,
        config: &Config,
        captures: &Captures,
    ) -> StepResult {
        let name = [
            "empty-mix",
            "first-material",
            "plane-on",
            "second-material",
            "blend-section",
        ][self.stage];
        if self.step.started.is_none() {
            if !settled || c.document_busy() {
                return StepResult::Pending;
            }
            match self.stage {
                0 => {
                    if !c.session.has_document() {
                        return StepResult::Pending;
                    }
                    c.start_screen = false;
                    c.start_mix(None, 1024);
                    c.action(UiAction::Request(CommandRequest::SetDisplacement {
                        displacement: Displacement::default(),
                    }));
                    c.action(UiAction::Request(CommandRequest::SetMode {
                        mode: ViewMode::ThreeD,
                    }));
                    c.action(UiAction::Request(CommandRequest::SetCamera {
                        camera: Camera {
                            yaw: 0.62,
                            pitch: 0.19,
                            distance: 2.6,
                            ..Default::default()
                        },
                    }));
                }
                1 => {
                    let Some(height) = c.session.snapshot().and_then(|s| {
                        s.graph.material_nodes().iter().find_map(|node| {
                            matches!(node.params, MaterialNodeParams::HeightFromAlbedo { .. })
                                .then_some(node.id)
                        })
                    }) else {
                        return StepResult::Pending;
                    };
                    for (parameter, value) in [
                        (
                            ParameterId::BandWeights,
                            ParameterValue::FloatVector(vec![0., -0.5, -1.]),
                        ),
                        (ParameterId::CoarseWeight, ParameterValue::Float(-1.)),
                    ] {
                        c.action(UiAction::Change {
                            address: ParameterAddress {
                                node: height,
                                parameter,
                            },
                            value,
                        });
                    }
                }
                2 => c.action(UiAction::Request(CommandRequest::SetDisplacement {
                    displacement: Displacement {
                        enabled: true,
                        strength: 0.15,
                        ..Default::default()
                    },
                })),
                3 => {
                    c.action(UiAction::Request(CommandRequest::SetDisplacement {
                        displacement: Displacement::default(),
                    }));
                    c.add_library_solid(
                        SolidValues {
                            albedo: [0.10, 0.30, 0.035],
                            roughness: 0.85,
                            height: 0.58,
                            ..Default::default()
                        },
                        None,
                    );
                    let node = c.session.view_state().selected_layer.expect("top material");
                    c.action(UiAction::Change {
                        address: ParameterAddress {
                            node,
                            parameter: ParameterId::HeightSoftness,
                        },
                        value: ParameterValue::Float(0.055),
                    });
                }
                4 => c.blend_view = c.session.view_state().selected_layer,
                _ => unreachable!(),
            }
            self.step.started = Some(Instant::now());
            return StepResult::Pending;
        }
        if self.capture_when(ctx, captures, name, settled && !c.document_busy()) {
            if self.stage == 0 {
                c.request_layer_photo(
                    LayerPhotoKind::Material,
                    config.input.clone().unwrap(),
                    None,
                );
            }
            if self.stage == 4 {
                StepResult::Complete
            } else {
                StepResult::Advance
            }
        } else {
            StepResult::Pending
        }
    }

    /// The New Mix dialog, a 4 m plane, the Setup tab, the layer menu and a
    /// mask view closed by clicking its layer row.
    fn mix_start(
        &mut self,
        ctx: &egui::Context,
        c: &mut Controls,
        settled: bool,
        config: &Config,
        captures: &Captures,
    ) -> StepResult {
        let name = [
            "new-mix-dialog",
            "plane-4m-tiled",
            "setup-tab",
            "layer-menu",
            "mask-view-open",
            "mask-view-closed",
        ][self.stage];
        let click = |driver: &mut Self, pos: egui::Pos2, button: egui::PointerButton| {
            driver
                .library_input
                .push_back(egui::Event::PointerMoved(pos));
            driver
                .library_input
                .extend([true, false].map(|pressed| egui::Event::PointerButton {
                    pos,
                    button,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                }));
        };
        let escape = |driver: &mut Self| {
            for pressed in [true, false] {
                driver.library_input.push_back(egui::Event::Key {
                    key: egui::Key::Escape,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                });
            }
        };
        if self.step.started.is_none() {
            if !settled || c.document_busy() || !c.session.has_document() {
                return StepResult::Pending;
            }
            match self.stage {
                0 => {
                    c.start_screen = false;
                    c.open_new_mix_dialog();
                    if let Some(draft) = c.input.new_mix.as_mut() {
                        draft.name = "Dune study".into();
                        draft.extent = 4096;
                    }
                }
                1 => {
                    if c.mix_needs_material() || c.empty_mix() {
                        return StepResult::Pending;
                    }
                    for request in [
                        CommandRequest::SetMode {
                            mode: ViewMode::ThreeD,
                        },
                        CommandRequest::SetMesh {
                            mesh: PreviewMesh::Plane,
                        },
                        CommandRequest::SetPreviewSetup {
                            setup: PreviewSetup {
                                plane_size: 4.0,
                                double_sided: false,
                            },
                        },
                        CommandRequest::SetCamera {
                            camera: Camera {
                                yaw: 0.55,
                                pitch: 0.62,
                                distance: 4.4,
                                ..Default::default()
                            },
                        },
                    ] {
                        c.action(UiAction::Request(request));
                    }
                }
                2 => {
                    c.preview.settings_tab = crate::compare::display_settings::SettingsTab::Setup;
                    #[cfg(feature = "harness")]
                    if let Some(id) = c.workspace.layout.viewport_popups.get("light") {
                        egui::Popup::open_id(ctx, *id);
                    } else {
                        return StepResult::Pending;
                    }
                }
                3 => {
                    escape(self);
                    c.add_library_solid(
                        SolidValues {
                            albedo: [0.42, 0.28, 0.16],
                            roughness: 0.8,
                            height: 0.55,
                            ..Default::default()
                        },
                        None,
                    );
                    let Some(node) = c.session.view_state().selected_layer else {
                        return StepResult::Pending;
                    };
                    let Some(row) = c.workspace.layout.layer_rows.get(&Some(node)).copied() else {
                        return StepResult::Pending;
                    };
                    click(self, row.center(), egui::PointerButton::Secondary);
                }
                4 => {
                    escape(self);
                    let Some(node) = c.session.view_state().selected_layer else {
                        return StepResult::Pending;
                    };
                    c.add_mask_and_open(node);
                }
                5 => {
                    let Some(node) = c.workspace.mix.mask_view else {
                        return StepResult::Pending;
                    };
                    let Some(row) = c.workspace.layout.layer_rows.get(&Some(node)).copied() else {
                        return StepResult::Pending;
                    };
                    click(self, row.center(), egui::PointerButton::Primary);
                }
                _ => unreachable!(),
            }
            self.step.started = Some(Instant::now());
            return StepResult::Pending;
        }
        let stable = self.library_input.is_empty()
            && self
                .step
                .started
                .is_some_and(|started| started.elapsed() >= Duration::from_millis(750));
        if !self.capture_when(ctx, captures, name, stable && settled && !c.document_busy()) {
            ctx.request_repaint_after(Duration::from_millis(30));
            return StepResult::Pending;
        }
        match self.stage {
            0 => {
                // Create at 1024 px to keep the capture run light; the dialog
                // above shows the 4096 choice.
                c.create_new_mix("Dune study", 1024);
                c.request_layer_photo(
                    LayerPhotoKind::Material,
                    config.input.clone().unwrap(),
                    None,
                );
                StepResult::Advance
            }
            5 => StepResult::Complete,
            _ => StepResult::Advance,
        }
    }

    /// The V-4b report, driven with real input at the reported window size:
    /// start a named mix, drop a library material, grow the plane in the
    /// Setup tab, press Escape and F over the viewport, then use the layer
    /// row's ⋮ and right-click menus on the base and on a second material.
    fn panel_clicks(
        &mut self,
        ctx: &egui::Context,
        c: &mut Controls,
        settled: bool,
        captures: &Captures,
    ) -> StepResult {
        use egui::{Event, Key, Modifiers, PointerButton};
        let name = [
            "new-mix-named",
            "plane-7.5m-setup",
            "plane-7.5m-framed",
            "base-layer-more-menu",
            "base-layer-context-menu",
            "material-layer-context-menu",
        ][self.stage];
        // Clicks a target once it is where it was on the previous frame, so a
        // layout that is still settling is not missed.
        let click = |driver: &mut Self, pos: egui::Pos2, button: PointerButton| {
            let target = egui::Rect::from_min_max(pos, pos);
            if driver.held_rect.replace(target) != Some(target) {
                return false;
            }
            driver.library_input.push_back(Event::PointerMoved(pos));
            driver
                .library_input
                .extend([true, false].map(|pressed| Event::PointerButton {
                    pos,
                    button,
                    pressed,
                    modifiers: Modifiers::NONE,
                }));
            true
        };
        let key = |driver: &mut Self, key: Key| {
            for pressed in [true, false] {
                driver.library_input.push_back(Event::Key {
                    key,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                });
            }
        };
        let drag = |driver: &mut Self, from: egui::Pos2, to: egui::Pos2| {
            driver.library_input.push_back(Event::PointerMoved(from));
            driver.library_input.push_back(Event::PointerButton {
                pos: from,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::NONE,
            });
            for step in 1..=12 {
                driver.library_input.push_back(Event::PointerMoved(
                    from + (to - from) * (step as f32 / 12.),
                ));
            }
            driver.library_input.push_back(Event::PointerButton {
                pos: to,
                button: PointerButton::Primary,
                pressed: false,
                modifiers: Modifiers::NONE,
            });
        };
        let stack = |c: &Controls| {
            c.session
                .snapshot()
                .map(|snapshot| layer_stack(&snapshot.graph))
                .unwrap_or_default()
        };
        if self.step.started.is_none() {
            // The slider drag moves on without waiting for each new render.
            // Before the mix exists there is no render to wait for.
            let dragging = (self.stage, self.sub_step) == (1, 4);
            let waits = !dragging && c.session.has_document();
            if !self.library_input.is_empty() || (waits && (!settled || c.document_busy())) {
                ctx.request_repaint_after(Duration::from_millis(30));
                return StepResult::Pending;
            }
            let layout = &c.workspace.layout;
            let center = layout.center.map(|rect| rect.center());
            let queued = match (self.stage, self.sub_step) {
                (0, 0) => {
                    if !ctx.input(|i| i.viewport().maximized.unwrap_or(false)) {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(true));
                        return StepResult::Pending;
                    }
                    c.start_screen = true;
                    false
                }
                (0, 1) => {
                    let Some(card) = layout.start_cards[1] else {
                        return StepResult::Pending;
                    };
                    if !click(self, card.center(), PointerButton::Primary) {
                        return StepResult::Pending;
                    }
                    false
                }
                (0, 2) => {
                    // Type once the dialog has focused its name field.
                    if c.input.new_mix.as_ref().is_none_or(|draft| draft.focus) {
                        return StepResult::Pending;
                    }
                    self.library_input
                        .push_back(Event::Text("Dune study".into()));
                    false
                }
                (0, 3) => {
                    let Some(create) = layout.viewport_buttons.get("new-mix-create") else {
                        return StepResult::Pending;
                    };
                    if !click(self, create.center(), PointerButton::Primary) {
                        return StepResult::Pending;
                    }
                    false
                }
                (0, _) => {
                    if c.input.new_mix.is_some() || !c.mix_needs_material() {
                        return StepResult::Pending;
                    }
                    true
                }
                (1, 0) => {
                    let (Some(tile), Some(center)) = (layout.library_items.first(), center) else {
                        return StepResult::Pending;
                    };
                    drag(self, tile.center(), center);
                    false
                }
                (1, 1) => {
                    if stack(c).len() != 1 {
                        return StepResult::Pending;
                    }
                    let Some(gear) = layout.viewport_buttons.get("light") else {
                        return StepResult::Pending;
                    };
                    if !click(self, gear.center(), PointerButton::Primary) {
                        return StepResult::Pending;
                    }
                    false
                }
                (1, 2) => {
                    let Some(tab) = layout.viewport_buttons.get("setup") else {
                        return StepResult::Pending;
                    };
                    if !click(self, tab.center(), PointerButton::Primary) {
                        return StepResult::Pending;
                    }
                    false
                }
                (1, 3) => {
                    let Some(&slider) = layout.viewport_buttons.get("setup-plane-size") else {
                        return StepResult::Pending;
                    };
                    // The tab's grid settles its columns a frame after it opens.
                    if self.held_rect.replace(slider) != Some(slider) {
                        return StepResult::Pending;
                    }
                    let rail = slider.left_center() + egui::vec2(3., 0.);
                    self.library_input.push_back(Event::PointerMoved(rail));
                    self.library_input.push_back(Event::PointerButton {
                        pos: rail,
                        button: PointerButton::Primary,
                        pressed: true,
                        modifiers: Modifiers::NONE,
                    });
                    false
                }
                (1, 4) => {
                    // Drag the handle until the slider reads 7.5 m, then let go.
                    let size = c.session.view_state().setup.plane_size;
                    let pos = ctx.pointer_latest_pos().unwrap_or_default();
                    if (size - 7.5).abs() < 1e-3 {
                        self.library_input.push_back(Event::PointerButton {
                            pos,
                            button: PointerButton::Primary,
                            pressed: false,
                            modifiers: Modifiers::NONE,
                        });
                    } else {
                        let step = if size < 7.5 { 2. } else { -1. };
                        self.library_input
                            .push_back(Event::PointerMoved(pos + egui::vec2(step, 0.)));
                        return StepResult::Pending;
                    }
                    false
                }
                (1, _) => true,
                (2, 0) => {
                    key(self, Key::Escape);
                    let Some(center) = center else {
                        return StepResult::Pending;
                    };
                    self.library_input.push_back(Event::PointerMoved(center));
                    key(self, Key::F);
                    false
                }
                (2, _) => true,
                (3, 0) => {
                    let Some(&base) = stack(c).first() else {
                        return StepResult::Pending;
                    };
                    let Some(more) = layout.layer_more.get(&base) else {
                        return StepResult::Pending;
                    };
                    if !click(self, more.center(), PointerButton::Primary) {
                        return StepResult::Pending;
                    }
                    false
                }
                (3, _) => true,
                (4, 0) => {
                    key(self, Key::Escape);
                    let Some(&base) = stack(c).first() else {
                        return StepResult::Pending;
                    };
                    let Some(row) = layout.layer_rows.get(&Some(base)) else {
                        return StepResult::Pending;
                    };
                    if !click(self, row.center(), PointerButton::Secondary) {
                        return StepResult::Pending;
                    }
                    false
                }
                (4, _) => true,
                (5, 0) => {
                    key(self, Key::Escape);
                    let (Some(tile), Some(center)) = (
                        layout.library_items.get(1).or(layout.library_items.first()),
                        center,
                    ) else {
                        return StepResult::Pending;
                    };
                    drag(self, tile.center(), center);
                    false
                }
                (5, 1) => {
                    let layers = stack(c);
                    if layers.len() != 2 {
                        return StepResult::Pending;
                    }
                    let Some(row) = layout.layer_rows.get(&Some(layers[1])) else {
                        return StepResult::Pending;
                    };
                    if !click(self, row.center(), PointerButton::Secondary) {
                        return StepResult::Pending;
                    }
                    false
                }
                (5, _) => true,
                _ => unreachable!(),
            };
            // Each scripted input counts as progress for the stall deadline.
            self.last_capture_at = Some(Instant::now());
            if queued {
                self.step.started = Some(Instant::now());
            } else {
                self.sub_step += 1;
            }
            return StepResult::Pending;
        }
        let stable = self.library_input.is_empty()
            && self
                .step
                .started
                .is_some_and(|started| started.elapsed() >= Duration::from_millis(750));
        if !self.capture_when(ctx, captures, name, stable && settled && !c.document_busy()) {
            ctx.request_repaint_after(Duration::from_millis(30));
            return StepResult::Pending;
        }
        let layers = stack(c);
        let menu = c
            .workspace
            .layout
            .layer_menu_items
            .keys()
            .copied()
            .collect::<Vec<_>>();
        let mut check = |ok: bool, what: String| {
            eprintln!(
                "panel-clicks {name}: {} {what}",
                if ok { "ok" } else { "FAILED" }
            );
            if !ok {
                self.failures.push(format!("{name}: {what}"));
            }
        };
        match self.stage {
            0 => check(
                c.title_document_name() == "Dune study",
                format!("title {:?}", c.title_document_name()),
            ),
            1 | 2 => {
                if self.stage == 1 {
                    check(
                        (c.session.view_state().setup.plane_size - 7.5).abs() < 1e-3,
                        format!("plane size {}", c.session.view_state().setup.plane_size),
                    );
                } else {
                    check(
                        c.messages.command.is_empty(),
                        format!("status after F {:?}", c.messages.command),
                    );
                }
                // The whole 7.5 m plane is framed, after the slider and after F.
                let framed = c.framed_camera();
                let camera = c.session.view_state().camera;
                check(
                    (camera.distance - framed.distance).abs() < 1e-3 && framed.distance > 3.,
                    format!("camera {camera:?} framed {framed:?}"),
                );
            }
            // The base offers what applies to it: no grouping or clipping.
            3 | 4 => check(
                ["rename", "duplicate-layer", "delete-layer", "layer-hide"]
                    .iter()
                    .all(|key| menu.contains(key))
                    && !menu.contains(&"group-layer"),
                format!("base {:?} menu {menu:?}", layers.first()),
            ),
            _ => check(
                [
                    "rename",
                    "duplicate-layer",
                    "delete-layer",
                    "layer-add-mask",
                    "layer-hide",
                    "group-layer",
                ]
                .iter()
                .all(|key| menu.contains(key)),
                format!("layers {layers:?} menu {menu:?}"),
            ),
        }
        self.sub_step = 0;
        if self.stage + 1 < 6 {
            return StepResult::Advance;
        }
        if !self.failures.is_empty() {
            panic!("panel click scenario failed: {:?}", self.failures);
        }
        StepResult::Complete
    }

    fn painting(
        &mut self,
        ctx: &egui::Context,
        c: &mut Controls,
        settled: bool,
        config: &Config,
        captures: &Captures,
    ) -> StepResult {
        if self.step.started.is_none() {
            if !settled || c.document_busy() || !c.session.has_document() {
                return StepResult::Pending;
            }
            if c.session.view_state().workspace != WorkspaceMode::Mix {
                c.start_screen = false;
                c.start_mix(None, 1024);
                c.request_layer_photo(
                    LayerPhotoKind::Material,
                    config.input.clone().unwrap(),
                    None,
                );
                return StepResult::Pending;
            }
            if c.mix_needs_material() {
                return StepResult::Pending;
            }
            let dab = |c: &mut Controls, uv| {
                c.paint_at(uv, PaintPhase::Begin);
                c.paint_at(uv, PaintPhase::End);
            };
            match self.stage {
                0 => {
                    c.action(UiAction::Request(CommandRequest::SetMode {
                        mode: ViewMode::TwoD,
                    }));
                    if let Some(node) = c.session.view_state().selected_layer {
                        for parameter in [
                            ParameterId::HeightFrequencyLow,
                            ParameterId::HeightFrequencyHigh,
                        ] {
                            c.action(UiAction::Change {
                                address: ParameterAddress { node, parameter },
                                value: ParameterValue::Float(0.28),
                            });
                        }
                    }
                    c.add_paint_layer();
                    c.inspectors.paint = PaintSettings {
                        color_on: false,
                        height_on: true,
                        height_mode: HeightPaintMode::Raise,
                        height_delta: 0.17,
                        ..Default::default()
                    };
                    c.set_brush(Brush {
                        radius: 0.105,
                        hardness: 0.19,
                        opacity: 1.0,
                        mode: MaskMode::Replace,
                        dynamics: BrushDynamics {
                            shape: BrushShape::Hexagon,
                            spacing: 0.18,
                            flow: 0.84,
                            angle: 14.0,
                            base_curve: 0.17,
                            ..Default::default()
                        },
                    })
                    .unwrap();
                }
                1 => {
                    c.action(UiAction::Request(CommandRequest::SetMode {
                        mode: ViewMode::ThreeD,
                    }));
                    c.action(UiAction::Request(CommandRequest::SetMesh {
                        mesh: PreviewMesh::Plane,
                    }));
                    c.action(UiAction::Request(CommandRequest::SetCamera {
                        camera: Camera {
                            yaw: 1.05,
                            pitch: 0.26,
                            distance: 2.1,
                            target: [0.; 3],
                        },
                    }));
                    c.preview.fit_pending = false;
                    c.action(UiAction::Request(CommandRequest::SetDisplacement {
                        displacement: Displacement {
                            enabled: true,
                            strength: 0.18,
                            ..Default::default()
                        },
                    }));
                    for uv in [[0.33, 0.42], [0.47, 0.54], [0.55, 0.36], [0.65, 0.48]] {
                        for _ in 0..4 {
                            dab(c, uv);
                        }
                    }
                }
                2 => {
                    c.inspectors.paint.height_mode = HeightPaintMode::Lower;
                    for uv in [[0.38, 0.66], [0.54, 0.72], [0.68, 0.62]] {
                        for _ in 0..3 {
                            dab(c, uv);
                        }
                    }
                }
                3 => {
                    c.action(UiAction::Request(CommandRequest::SetMode {
                        mode: ViewMode::TwoD,
                    }));
                    super::color_picker::open_armed_for_capture(ctx);
                }
                _ => unreachable!(),
            }
            self.step.started = Some(Instant::now());
            return StepResult::Pending;
        }
        let name = [
            "brush-dock",
            "raised-brick",
            "raise-and-lower",
            "color-eyedropper",
        ][self.stage];
        let ready = settled
            && !c.document_busy()
            && self
                .step
                .started
                .is_some_and(|start| start.elapsed() >= Duration::from_millis(300));
        if !ready {
            ctx.request_repaint_after(Duration::from_millis(33));
        }
        if self.capture_when(ctx, captures, name, ready) {
            if self.stage == 3 {
                StepResult::Complete
            } else {
                StepResult::Advance
            }
        } else {
            StepResult::Pending
        }
    }

    fn layer_tools(
        &mut self,
        ctx: &egui::Context,
        c: &mut Controls,
        settled: bool,
        config: &Config,
        captures: &Captures,
    ) -> StepResult {
        let name = [
            "layers",
            "blur-underlying-zero",
            "blur-underlying-high",
            "channels",
            "mask-components",
            "texture-map-sources",
        ][self.stage];
        let popup = match self.stage {
            4 => Some("mask-components"),
            5 => Some("mask-texture-source"),
            _ => None,
        };
        if self.step.started.is_none() {
            if !settled || c.document_busy() {
                return StepResult::Pending;
            }
            match self.stage {
                0 if !c.session.has_document() => return StepResult::Pending,
                0 if c.session.view_state().workspace != WorkspaceMode::Mix => {
                    c.start_screen = false;
                    c.start_mix(None, 1024);
                    c.request_layer_photo(
                        LayerPhotoKind::Material,
                        config.input.clone().unwrap(),
                        None,
                    );
                    return StepResult::Pending;
                }
                0 if c.mix_needs_material() => return StepResult::Pending,
                0 => {}
                1 => {
                    c.add_library_solid(
                        SolidValues {
                            albedo: [0.075, 0.14, 0.026],
                            height: 0.47,
                            roughness: 0.76,
                            ..Default::default()
                        },
                        None,
                    );
                    let node = c.session.view_state().selected_layer.unwrap();
                    for (parameter, value) in [
                        (ParameterId::HeightSoftness, 0.085),
                        (ParameterId::LayerOpacity, 0.72),
                    ] {
                        c.action(UiAction::Change {
                            address: ParameterAddress { node, parameter },
                            value: ParameterValue::Float(value),
                        });
                    }
                    c.action(UiAction::Request(CommandRequest::SetMode {
                        mode: ViewMode::TwoD,
                    }));
                }
                2 => {
                    let node = c.session.view_state().selected_layer.unwrap();
                    c.action(UiAction::Change {
                        address: ParameterAddress {
                            node,
                            parameter: ParameterId::BlurUnderlying,
                        },
                        value: ParameterValue::Float(96.0),
                    });
                }
                3 => {
                    let node = c.session.view_state().selected_layer.unwrap();
                    ctx.data_mut(|d| {
                        d.insert_temp(egui::Id::unique((node, "open-channel-section")), true)
                    });
                }
                4 | 5 => {
                    let node = c.session.view_state().selected_layer.unwrap();
                    if self.stage == 4 && c.workspace.mix.mask_view != Some(node) {
                        c.add_mask_and_open(node);
                        return StepResult::Pending;
                    }
                    if self.stage == 5 && c.workspace.mix.mask_item != Some(1) {
                        c.action(UiAction::Request(CommandRequest::EditMaskItem {
                            node,
                            edit: MaskItemEdit::Set {
                                id: 1,
                                kind: MaskItemKind::Component {
                                    source: MaskComponent::BaseMap {
                                        channel: LayerMaskChannel::Height,
                                        adjustments: Default::default(),
                                    },
                                    op: MaskOp::Normal,
                                    opacity: 1.0,
                                },
                                gesture: None,
                            },
                        }));
                        c.workspace.mix.mask_item = Some(1);
                        return StepResult::Pending;
                    }
                    #[cfg(feature = "harness")]
                    if let Some(id) =
                        popup.and_then(|key| c.workspace.layout.viewport_popups.get(key))
                    {
                        egui::Popup::open_id(ctx, *id);
                    } else {
                        return StepResult::Pending;
                    }
                }
                _ => unreachable!(),
            }
            self.step.started = Some(Instant::now());
            return StepResult::Pending;
        }
        let stable = self
            .step
            .started
            .is_some_and(|started| started.elapsed() >= Duration::from_millis(750));
        if !self.capture_when(ctx, captures, name, stable && settled && !c.document_busy()) {
            ctx.request_repaint_after(Duration::from_millis(30));
            return StepResult::Pending;
        }
        if popup.is_some() {
            egui::Popup::close_all(ctx);
        }
        if self.stage == 5 {
            StepResult::Complete
        } else {
            StepResult::Advance
        }
    }

    fn viewport(
        &mut self,
        ctx: &egui::Context,
        c: &mut Controls,
        settled: bool,
        config: &Config,
        captures: &Captures,
    ) -> StepResult {
        let name = [
            "empty-checkered-mix",
            "two-materials-displacement-off",
            "two-materials-default-displacement",
            "two-materials-orbited",
            "two-materials-low-angle",
            "view-modes",
            "environment-presets",
            "display-performance",
            "preview-ball-default-displacement",
        ][self.stage];
        let popup = match self.stage {
            5 => Some("view-mode"),
            6 => Some("sky"),
            7 => Some("light"),
            _ => None,
        };
        if self.step.started.is_none() {
            if !settled || c.document_busy() {
                return StepResult::Pending;
            }
            match self.stage {
                0 => {
                    c.start_screen = false;
                    c.start_mix(None, 1024);
                }
                1 => {
                    if c.mix_needs_material() {
                        return StepResult::Pending;
                    }
                    c.add_library_solid(
                        SolidValues {
                            albedo: [0.12, 0.075, 0.032],
                            height: 0.47,
                            roughness: 0.86,
                            ..Default::default()
                        },
                        None,
                    );
                    let node = c.session.view_state().selected_layer.expect("top material");
                    for (parameter, value) in [
                        (ParameterId::HeightSoftness, 0.085),
                        (ParameterId::LayerOpacity, 0.64),
                    ] {
                        c.action(UiAction::Change {
                            address: ParameterAddress { node, parameter },
                            value: ParameterValue::Float(value),
                        });
                    }
                    c.action(UiAction::Request(CommandRequest::SetDisplacement {
                        displacement: Displacement::default(),
                    }));
                }
                2 => c.action(UiAction::Request(CommandRequest::SetDisplacement {
                    displacement: Displacement::for_new_document(),
                })),
                3 | 4 => {
                    let mut camera = c.session.view_state().camera;
                    if self.stage == 3 {
                        camera.yaw = std::f32::consts::PI;
                    } else {
                        camera.yaw = 20_f32.to_radians();
                        camera.pitch = 12_f32.to_radians();
                    }
                    c.action(UiAction::Request(CommandRequest::SetCamera { camera }));
                }
                8 => c.set_mix_preview_shape(Some(PreviewMesh::PreviewBall)),
                _ => {
                    if self.stage == 5
                        && c.workspace.mix.mask_view.is_none()
                        && let Some(node) = c.session.view_state().selected_layer
                    {
                        c.action(UiAction::Request(CommandRequest::AddMask { node }));
                        c.open_mask_view(node);
                    }
                    #[cfg(feature = "harness")]
                    if let Some(id) =
                        popup.and_then(|key| c.workspace.layout.viewport_popups.get(key))
                    {
                        egui::Popup::open_id(ctx, *id);
                    } else {
                        return StepResult::Pending;
                    }
                }
            }
            self.step.started = Some(Instant::now());
            return StepResult::Pending;
        }
        let popup_settled = popup.is_none()
            || self
                .step
                .started
                .is_some_and(|started| started.elapsed() >= Duration::from_millis(250));
        if !self.capture_when(
            ctx,
            captures,
            name,
            popup_settled && settled && !c.document_busy(),
        ) {
            return StepResult::Pending;
        }
        if self.stage == 0 {
            c.request_layer_photo(
                LayerPhotoKind::Material,
                config.input.clone().unwrap(),
                None,
            );
        }
        if popup.is_some() {
            egui::Popup::close_all(ctx);
        }
        if self.stage == 5 {
            c.workspace.mix.mask_view = None;
        }
        if self.stage == 8 {
            StepResult::Complete
        } else {
            StepResult::Advance
        }
    }

    fn displacement(
        &mut self,
        ctx: &egui::Context,
        c: &mut Controls,
        settled: bool,
        config: &Config,
        captures: &Captures,
    ) -> StepResult {
        use crate::controls::DocumentFamily;

        match self.stage {
            4 => {
                c.action(UiAction::Request(CommandRequest::SetWorkspace {
                    mode: WorkspaceMode::Mix,
                }));
                c.drop_paths(vec![config.snapshot_displacement.clone().unwrap()]);
                return StepResult::Advance;
            }
            5 => {
                if matches!(
                    c.workspace.mix.model.bake_status,
                    Some(texelith_gpu::mesh_maps::ModelBakeStatus::Ready { .. })
                ) {
                    c.request_layer_photo(
                        LayerPhotoKind::Material,
                        config.input.clone().unwrap(),
                        None,
                    );
                    return StepResult::Advance;
                }
                return StepResult::Pending;
            }
            _ => {}
        }
        let (name, mesh, camera) = match self.stage {
            0 | 1 => (
                if self.stage == 0 {
                    "plane-off"
                } else {
                    "plane-on"
                },
                Some(PreviewMesh::Plane),
                Camera {
                    yaw: 1.11,
                    pitch: 0.26,
                    distance: 2.5,
                    ..Default::default()
                },
            ),
            2 | 3 => (
                if self.stage == 2 {
                    "preview-ball-off"
                } else {
                    "preview-ball-on"
                },
                Some(PreviewMesh::PreviewBall),
                Camera {
                    yaw: 0.62,
                    pitch: 0.16,
                    distance: 3.25,
                    ..Default::default()
                },
            ),
            6 | 7 => (
                if self.stage == 6 {
                    "mix-model-off"
                } else {
                    "mix-model-on"
                },
                None,
                Camera {
                    yaw: 0.72,
                    pitch: 0.23,
                    distance: 3.35,
                    ..Default::default()
                },
            ),
            _ => unreachable!(),
        };
        if self.step.started.is_none() {
            if !settled
                || c.document_busy()
                || !c.session.has_document()
                || (mesh.is_none() && (c.active != DocumentFamily::Mix || !c.viewing_bound_model()))
            {
                return StepResult::Pending;
            }
            c.preview.split_view = false;
            c.preview.fit_pending = false;
            c.workspace.inspector_open = Some(false);
            c.workspace.library_open = Some(false);
            if let Some(mesh) = mesh {
                c.action(UiAction::Request(CommandRequest::SetMesh { mesh }));
            }
            if matches!(self.stage, 0 | 6) {
                // Light mortar in the fixture should sit below the brick faces.
                let band_node = c.session.snapshot().and_then(|snapshot| {
                    snapshot.graph.material_nodes().iter().find_map(|node| {
                        matches!(node.params, MaterialNodeParams::HeightFromAlbedo { .. })
                            .then_some(node.id)
                    })
                });
                if let Some(node) = band_node {
                    for (parameter, value) in [
                        (
                            ParameterId::BandWeights,
                            ParameterValue::FloatVector(vec![0., -0.5, -1.]),
                        ),
                        (ParameterId::CoarseWeight, ParameterValue::Float(-1.)),
                    ] {
                        c.action(UiAction::Change {
                            address: ParameterAddress { node, parameter },
                            value,
                        });
                    }
                }
                if self.stage == 6
                    && let Some(node) = c.session.view_state().selected_layer
                {
                    c.action(UiAction::Change {
                        address: ParameterAddress {
                            node,
                            parameter: ParameterId::HeightBlend,
                        },
                        value: ParameterValue::Bool(false),
                    });
                }
            }
            for command in [
                CommandRequest::SetMode {
                    mode: ViewMode::ThreeD,
                },
                CommandRequest::SetCamera { camera },
                CommandRequest::SetDisplacement {
                    displacement: texelith_core::Displacement {
                        enabled: self.stage % 2 == 1,
                        strength: 0.15,
                        ..Default::default()
                    },
                },
            ] {
                c.action(UiAction::Request(command));
            }
            self.step.started = Some(Instant::now());
            return StepResult::Pending;
        }
        if self.capture_when(ctx, captures, name, settled) {
            if self.stage == 7 {
                StepResult::Complete
            } else {
                StepResult::Advance
            }
        } else {
            StepResult::Pending
        }
    }

    fn uv_texture(
        &mut self,
        ctx: &egui::Context,
        c: &mut Controls,
        settled: bool,
        mesh: &std::path::Path,
        captures: &Captures,
    ) -> StepResult {
        if !c.session.has_document() {
            return StepResult::Pending;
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
            return StepResult::Advance;
        }
        if !settled || !matches!(c.session.view_state().mesh, PreviewMesh::Custom(_)) {
            return StepResult::Pending;
        }
        if self.stage == 1 && self.step.started.is_none() {
            c.action(UiAction::Request(CommandRequest::SetCamera {
                camera: Camera {
                    yaw: 0.62,
                    pitch: 0.50,
                    distance: 5.8,
                    target: [0.; 3],
                },
            }));
            self.step.started = Some(Instant::now());
            return StepResult::Pending;
        }
        c.preview.mesh_hint = crate::compare::MeshHint::Dismissed;
        let name = if self.stage == 1 {
            "tileable-model"
        } else {
            "uv-model-tile-panel"
        };
        if self.capture_complete(captures, name) {
            if self.stage == 2 {
                return StepResult::Complete;
            }
            c.action(UiAction::Request(CommandRequest::SetMaterialIntent {
                intent: MaterialIntent::UvTexture,
            }));
            return StepResult::Advance;
        } else if !self.step.requested
            && self.step.started.get_or_insert_with(Instant::now).elapsed()
                > Duration::from_millis(800)
        {
            self.request_capture(ctx, captures, name);
        }
        StepResult::Pending
    }

    fn atlas(
        &mut self,
        ctx: &egui::Context,
        c: &mut Controls,
        settled: bool,
        folder: &std::path::Path,
        captures: &Captures,
    ) -> StepResult {
        if !settled || c.document_busy() {
            return StepResult::Pending;
        }
        let Some(node) = c.session.view_state().selected_layer else {
            return StepResult::Pending;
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
            return StepResult::Advance;
        }
        let Some(super::layers::MaterialLayer {
            source: super::layers::MaterialPropertiesSource::Set(maps),
            ..
        }) = super::layers::material_layer(&c.session, node)
        else {
            return StepResult::Pending;
        };
        let name = if self.stage == 1 {
            "brick-atlas"
        } else {
            "atlas-region-picker"
        };
        if self.capture_complete(captures, name) {
            if self.stage == 2 {
                return StepResult::Complete;
            }
            return StepResult::Advance;
        } else if self.step.started.is_none() {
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
                    .mix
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
                    .mix
                    .atlas
                    .as_mut()
                    .expect("decoded atlas sheet")
                    .detect();
            }
            self.step.started = Some(Instant::now());
        } else if !self.step.requested
            && self.step.started.unwrap().elapsed() > Duration::from_millis(800)
        {
            self.request_capture(ctx, captures, name);
        }
        StepResult::Pending
    }

    fn surface_controls(
        &mut self,
        ctx: &egui::Context,
        c: &mut Controls,
        settled: bool,
        image: &std::path::Path,
        captures: &Captures,
        channels: bool,
    ) -> StepResult {
        if self.stage == 3 {
            return StepResult::Complete;
        }
        if !settled || c.document_busy() {
            return StepResult::Pending;
        }
        let Some(doc) = c.session().layer_document() else {
            return StepResult::Pending;
        };
        if self.stage == 0 {
            let Some(rock) = doc.layers.layers.first() else {
                return StepResult::Pending;
            };
            c.action(UiAction::Change {
                address: ParameterAddress {
                    node: rock.id.node(),
                    parameter: ParameterId::HeightBlend,
                },
                value: ParameterValue::Bool(false),
            });
            c.request_layer_photo(LayerPhotoKind::Material, image.to_owned(), None);
            return StepResult::Advance;
        }
        if doc.layers.layers.len() != 2 {
            return StepResult::Pending;
        }
        let node = doc.layers.layers[1].id.node();
        let rock = doc.layers.layers[0].id.node();
        let name = match (channels, self.stage) {
            (true, 1) => "material-channels",
            (true, _) => "layer-colour-tags",
            (false, 1) => "placement-tiling",
            (false, _) => "placement-freeform",
        };
        if self.capture_complete(captures, name) {
            return StepResult::Advance;
        } else if self.step.started.is_none() {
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
            self.step.started = Some(Instant::now());
        } else if !self.step.requested
            && self
                .step
                .started
                .is_some_and(|t| t.elapsed() > Duration::from_millis(800))
        {
            self.request_capture(ctx, captures, name);
        }
        StepResult::Pending
    }

    /// B-2 evidence: a Worley grime layer over the base photo in Multiply,
    /// then Overlay, then its height in Normal and in Add mode with the channel
    /// rows open, then the Blend mode and Height channel dropdowns opened.
    fn blend_modes(
        &mut self,
        ctx: &egui::Context,
        c: &mut Controls,
        settled: bool,
        captures: &Captures,
    ) -> StepResult {
        const NAMES: [&str; 6] = [
            "blend-multiply-grime",
            "blend-overlay",
            "blend-height-normal",
            "blend-height-add",
            "blend-mode-dropdown",
            "blend-channel-dropdown",
        ];
        let Some(&name) = NAMES.get(self.stage) else {
            return StepResult::Complete;
        };
        if self.capture_complete(captures, name) {
            return if self.stage + 1 == NAMES.len() {
                StepResult::Complete
            } else {
                StepResult::Advance
            };
        }
        if !settled || c.document_busy() {
            return StepResult::Pending;
        }
        let Some(layers) = c
            .session()
            .layer_document()
            .map(|d| d.layers.layers.clone())
        else {
            return StepResult::Pending;
        };
        let change = |c: &mut Controls, node, parameter, value| {
            c.action(UiAction::Change {
                address: ParameterAddress { node, parameter },
                value,
            });
        };
        let grime = |values: [[f32; 3]; 2]| {
            ParameterValue::Noise(NoiseSurface {
                kind: NoiseKind::Worley,
                scale: 6,
                contrast: 1.5,
                colour_a: values[0],
                colour_b: values[1],
                ..Default::default()
            })
        };
        let height = LayerChannels::CHANNELS
            .iter()
            .position(|p| *p == OutputPort::Height)
            .unwrap();
        if self.step.started.is_none() {
            if self.stage == 0 {
                if layers.is_empty() {
                    return StepResult::Pending;
                }
                c.close_palette();
                c.workspace.library_open = Some(false);
                c.workspace.inspector_open = Some(true);
                c.add_library_entry(super::library::LibraryDrag::Noise, None);
                let node = c.session.view_state().selected_layer.expect("grime layer");
                change(
                    c,
                    node,
                    ParameterId::HeightBlend,
                    ParameterValue::Bool(false),
                );
                change(
                    c,
                    node,
                    ParameterId::NoiseSurface,
                    grime([[0.16, 0.12, 0.08], [1.0, 0.98, 0.94]]),
                );
                change(
                    c,
                    node,
                    ParameterId::LayerBlend,
                    ParameterValue::LayerBlend(LayerBlend::Multiply),
                );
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
            } else {
                let Some(node) = layers.last().map(|l| l.id.node()) else {
                    return StepResult::Pending;
                };
                match self.stage {
                    1 => {
                        change(
                            c,
                            node,
                            ParameterId::NoiseSurface,
                            grime([[0.12, 0.1, 0.08], [0.9, 0.86, 0.8]]),
                        );
                        change(
                            c,
                            node,
                            ParameterId::LayerBlend,
                            ParameterValue::LayerBlend(LayerBlend::Overlay),
                        );
                    }
                    2 => {
                        // Normal: the grime's relief replaces the brick height.
                        c.action(UiAction::Request(CommandRequest::SelectMap {
                            map: MapKind::Height,
                        }));
                    }
                    3 => {
                        let mut channels = layers.last().unwrap().channels;
                        channels.height_mode = HeightBlendMode::Add;
                        channels.surface_mode = SurfaceBlendMode::Multiply;
                        change(
                            c,
                            node,
                            ParameterId::LayerChannels,
                            ParameterValue::LayerChannels(channels),
                        );
                        c.action(UiAction::Request(CommandRequest::SelectMap {
                            map: MapKind::Height,
                        }));
                        ctx.data_mut(|d| {
                            d.insert_temp(egui::Id::unique((node, "open-channel-section")), true)
                        });
                    }
                    stage => {
                        let slot = if stage == 4 { 6 } else { height };
                        let Some(id) = c.workspace.layout.blend_mode_ids[slot] else {
                            return StepResult::Pending;
                        };
                        egui::Popup::open_id(ctx, id.with("popup"));
                    }
                }
            }
            self.step.started = Some(Instant::now());
        } else if !self.step.requested
            && self
                .step
                .started
                .is_some_and(|t| t.elapsed() > Duration::from_millis(1200))
        {
            self.request_capture(ctx, captures, name);
        }
        StepResult::Pending
    }

    /// The README Mix gallery at 1920×1080: the start screen, a Noise layer
    /// over the base photo in four blend modes, the gallery photo
    /// height-blended over the base with moss in the cavities, and the same
    /// stack painted on the Cube preview shape.
    fn gallery(
        &mut self,
        ctx: &egui::Context,
        c: &mut Controls,
        settled: bool,
        config: &Config,
        captures: &Captures,
    ) -> StepResult {
        let name = GALLERY[self.stage];
        // Native 1920×1080 pixels. The forced scale of 1.0 applies a frame
        // after startup, so compare physical sizes on every frame.
        let physical = egui::vec2(1920., 1080.);
        let scale = ctx.pixels_per_point();
        if (ctx.content_rect().size() * scale - physical)
            .abs()
            .max_elem()
            > 1.
        {
            if !self.step.requested {
                ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(physical / scale));
            }
            return StepResult::Pending;
        }
        // The start screen has no material to settle.
        let ready = (self.stage == 0 || settled) && !c.document_busy();
        let change = |c: &mut Controls, node, parameter, value| {
            c.action(UiAction::Change {
                address: ParameterAddress { node, parameter },
                value,
            });
        };
        let port = |port| {
            LayerChannels::CHANNELS
                .iter()
                .position(|p| *p == port)
                .unwrap()
        };
        let layer_count = c
            .session()
            .layer_document()
            .map_or(0, |d| d.layers.layers.len());
        let top = c
            .session
            .view_state()
            .selected_layer
            .filter(|node| !c.is_mix_base(*node));
        let channels_of = |c: &Controls, node: NodeId| {
            c.session()
                .layer_document()
                .and_then(|d| d.layers.layer(LayerId(node.0)).map(|l| l.channels))
                .unwrap_or_default()
        };
        if self.step.started.is_none() {
            if !ready {
                ctx.request_repaint_after(Duration::from_millis(33));
                return StepResult::Pending;
            }
            match self.stage {
                0 if !c.start_screen => return StepResult::Pending,
                0 => {}
                1 => {
                    if !c.session.has_document() || c.mix_needs_material() || layer_count != 1 {
                        return StepResult::Pending;
                    }
                    return StepResult::Advance;
                }
                2 => {
                    c.close_palette();
                    c.workspace.library_open = Some(false);
                    c.workspace.inspector_open = Some(true);
                    // Flat 2D maps show each mode's result without lighting.
                    for request in [
                        CommandRequest::SelectMap {
                            map: MapKind::Albedo,
                        },
                        CommandRequest::SetMode {
                            mode: ViewMode::TwoD,
                        },
                    ] {
                        c.action(UiAction::Request(request));
                    }
                    c.preview.split_view = false;
                    c.preview.revision += 1;
                    if let Some(base) = c
                        .session()
                        .layer_document()
                        .and_then(|d| d.mix_base_layer())
                    {
                        c.action(UiAction::Request(CommandRequest::RenameLayer {
                            node: base.node(),
                            name: "Rock wall".into(),
                        }));
                    }
                }
                3 => {
                    c.add_library_entry(super::library::LibraryDrag::Noise, None);
                    let node = c.session.view_state().selected_layer.expect("Noise layer");
                    c.action(UiAction::Request(CommandRequest::RenameLayer {
                        node,
                        name: "Rust stains".into(),
                    }));
                    change(
                        c,
                        node,
                        ParameterId::HeightBlend,
                        ParameterValue::Bool(false),
                    );
                    change(
                        c,
                        node,
                        ParameterId::NoiseSurface,
                        ParameterValue::Noise(NoiseSurface {
                            kind: NoiseKind::Perlin,
                            scale: 3,
                            octaves: 3,
                            contrast: 2.0,
                            colour_a: [0.5, 0.1, 0.0],
                            colour_b: [1.0, 1.0, 1.0],
                            roughness_a: 0.85,
                            roughness_b: 0.85,
                            height_amount: 1.0,
                            ..Default::default()
                        }),
                    );
                    // The colour modes keep the base relief; the last capture adds it.
                    let mut channels = LayerChannels::default();
                    channels.enabled[port(OutputPort::Height)] = false;
                    channels.enabled[port(OutputPort::Normal)] = false;
                    change(
                        c,
                        node,
                        ParameterId::LayerChannels,
                        ParameterValue::LayerChannels(channels),
                    );
                }
                4..=6 => {
                    let Some(node) = top else {
                        return StepResult::Pending;
                    };
                    let blend = [
                        LayerBlend::Multiply,
                        LayerBlend::Overlay,
                        LayerBlend::Multiply,
                    ][self.stage - 4];
                    change(
                        c,
                        node,
                        ParameterId::LayerBlend,
                        ParameterValue::LayerBlend(blend),
                    );
                    if self.stage == 6 {
                        let mut channels = channels_of(c, node);
                        channels.enabled = [true; 6];
                        channels.height_mode = HeightBlendMode::Add;
                        change(
                            c,
                            node,
                            ParameterId::LayerChannels,
                            ParameterValue::LayerChannels(channels),
                        );
                        c.action(UiAction::Request(CommandRequest::SelectMap {
                            map: MapKind::Height,
                        }));
                    }
                }
                7 => {
                    let Some(node) = top else {
                        return StepResult::Pending;
                    };
                    c.action(UiAction::Request(CommandRequest::RemoveLayer { node }));
                    c.request_layer_photo(
                        LayerPhotoKind::Material,
                        config.gallery_snapshots.clone().unwrap(),
                        None,
                    );
                }
                8 => {
                    let Some(brick) = top else {
                        return StepResult::Pending;
                    };
                    c.action(UiAction::Request(CommandRequest::RenameLayer {
                        node: brick,
                        name: GALLERY_LAYER.into(),
                    }));
                    // The rock shows through in large patches: the brick
                    // sits low with little fine relief, and the rock's
                    // large-scale stone shapes rise above it.
                    for (parameter, value) in [
                        (ParameterId::HeightOffset, -0.73),
                        (ParameterId::HeightSoftness, 0.1),
                        (ParameterId::HeightFrequencyLow, 0.6),
                        (ParameterId::HeightFrequencyHigh, 0.2),
                        (ParameterId::HeightFrequencyRadius, 48.0),
                    ] {
                        change(c, brick, parameter, ParameterValue::Float(value));
                    }
                    if let Some(base) = c
                        .session()
                        .layer_document()
                        .and_then(|d| d.mix_base_layer())
                    {
                        for (parameter, value) in [
                            (ParameterId::HeightFrequencyLow, 1.8),
                            (ParameterId::HeightFrequencyHigh, 0.35),
                            (ParameterId::HeightFrequencyRadius, 48.0),
                        ] {
                            change(c, base.node(), parameter, ParameterValue::Float(value));
                        }
                    }
                    // The photo layer imported last owns the newest height
                    // node. Its light mortar should sit below the brick faces.
                    let mortar = c.session().snapshot().and_then(|snapshot| {
                        snapshot
                            .graph
                            .material_nodes()
                            .iter()
                            .filter(|node| {
                                matches!(node.params, MaterialNodeParams::HeightFromAlbedo { .. })
                            })
                            .map(|node| node.id)
                            .max_by_key(|id| id.0)
                    });
                    if let Some(node) = mortar {
                        for (parameter, value) in [
                            (
                                ParameterId::BandWeights,
                                ParameterValue::FloatVector(vec![0., -0.5, -1.]),
                            ),
                            (ParameterId::CoarseWeight, ParameterValue::Float(-1.)),
                        ] {
                            change(c, node, parameter, value);
                        }
                    }
                    let moss =
                        crate::library::smart::builtin_index("moss-in-crevices").expect("built-in");
                    c.insert_builtin_smart(moss, Some(brick))
                        .expect("insert Moss in crevices");
                    c.workspace.library_open = Some(true);
                    c.workspace.library_filter = super::library::LibraryFilter::All;
                    gallery_view(
                        c,
                        PreviewMesh::Plane,
                        Camera {
                            yaw: 0.6,
                            pitch: 0.38,
                            distance: 1.9,
                            ..Default::default()
                        },
                        0.0,
                    );
                }
                9 => {
                    c.workspace.library_open = Some(false);
                    gallery_view(
                        c,
                        // Mix offers Plane, Sphere, Cube and Cylinder in Setup.
                        PreviewMesh::Cube,
                        Camera {
                            yaw: 0.68,
                            pitch: 0.32,
                            distance: 3.0,
                            ..Default::default()
                        },
                        // Turn the light so both visible faces are lit.
                        320.0,
                    );
                    c.add_paint_layer();
                    gallery_paint(c);
                    c.set_brush_enabled(true);
                }
                _ => unreachable!(),
            }
            eprintln!("Gallery stage {}: {name}", self.stage);
            // Each stage gets the full stall timeout, photo imports included.
            self.last_capture_at = Some(Instant::now());
            self.step.started = Some(Instant::now());
            return StepResult::Pending;
        }
        if name.is_empty() {
            // Wait for the photo layer above the base.
            return if ready && layer_count == 2 && top.is_some() && c.selected_material_layer() {
                StepResult::Advance
            } else {
                StepResult::Pending
            };
        }
        // The smart material selects its group; show the photo layer's Blend section.
        if self.stage == 8 && ready && !self.step.requested {
            let photo = c.session().layer_document().and_then(|d| {
                d.layers
                    .layers
                    .iter()
                    .find(|l| l.name.as_deref() == Some(GALLERY_LAYER))
                    .map(|l| l.id.node())
            });
            let selected = c.session.view_state().selected_layer;
            if photo.is_some() && selected != photo {
                let group = selected.filter(|node| {
                    c.session().layer_document().is_some_and(|d| {
                        d.layers.layer(LayerId(node.0)).is_some_and(|l| {
                            l.name.is_none() && matches!(l.kind, LayerKind::Group { .. })
                        })
                    })
                });
                if let Some(node) = group {
                    c.action(UiAction::Request(CommandRequest::RenameLayer {
                        node,
                        name: "Moss".into(),
                    }));
                }
                c.action(UiAction::Request(CommandRequest::SelectLayer {
                    node: photo,
                }));
                self.step.started = Some(Instant::now());
            }
        }
        let stable = ready
            && (self.stage == 0 || c.map_thumbnails_current())
            && self
                .step
                .started
                .is_some_and(|started| started.elapsed() >= Duration::from_millis(1500));
        if !stable {
            ctx.request_repaint_after(Duration::from_millis(33));
        }
        if !self.capture_when(ctx, captures, name, stable) {
            return StepResult::Pending;
        }
        if self.stage == 0 {
            c.start_screen = false;
            c.create_new_mix("Rock and brick", 2048);
            c.request_layer_photo(
                LayerPhotoKind::Material,
                config.input.clone().unwrap(),
                None,
            );
        }
        if self.stage + 1 == GALLERY.len() {
            StepResult::Complete
        } else {
            StepResult::Advance
        }
    }

    fn procedural_surface(
        &mut self,
        ctx: &egui::Context,
        c: &mut Controls,
        settled: bool,
        source: crate::startup::SnapshotSurface,
        captures: &Captures,
    ) -> StepResult {
        let liquid = source == crate::startup::SnapshotSurface::Liquid;
        let name = if liquid { "brick-liquid" } else { "rock-noise" };
        if self.step.requested {
            return StepResult::finishing(self.capture_complete(captures, name));
        }
        if !settled || c.document_busy() {
            return StepResult::Pending;
        }
        if self.step.started.is_none() {
            let Some(base) = c.session.view_state().selected_layer else {
                return StepResult::Pending;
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
            self.step.started = Some(Instant::now());
        } else if self
            .step
            .started
            .is_some_and(|t| t.elapsed() > Duration::from_millis(800))
        {
            self.request_capture(ctx, captures, name);
        }
        StepResult::Pending
    }

    fn weathering(
        &mut self,
        ctx: &egui::Context,
        c: &mut Controls,
        settled: bool,
        captures: &Captures,
    ) -> StepResult {
        let Some(&name) =
            ["weathering-mask", "weathering-albedo", "position-gradient"].get(self.stage)
        else {
            return StepResult::Complete;
        };
        if self.capture_complete(captures, name) {
            return StepResult::Advance;
        }
        if !settled || c.batch.interactive_import.is_some() || c.session().snapshot().is_none() {
            return StepResult::Pending;
        }
        if self.step.started.is_none() {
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
                c.workspace.mix.mask_view = Some(node);
                c.workspace.mix.mask_item = Some(2);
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
                c.workspace.mix.mask_item = Some(1);
            }
            if self.stage == 1 {
                c.end_mask_view();
            } else {
                let snapshot = c.session().snapshot().expect("weathering snapshot");
                let mask = snapshot
                    .graph
                    .layer_mask_output(node)
                    .expect("weathering mask");
                c.select_mask_view(mask);
            }
            self.step.started = Some(Instant::now());
        } else if !self.step.requested
            && self
                .step
                .started
                .is_some_and(|started| started.elapsed() > Duration::from_millis(800))
        {
            self.request_capture(ctx, captures, name);
        }
        StepResult::Pending
    }

    fn flatten(
        &mut self,
        ctx: &egui::Context,
        c: &mut Controls,
        settled: bool,
        captures: &Captures,
    ) -> StepResult {
        let Some(&name) = [
            "flatten-group-before",
            "flatten-group-after",
            "mask-preset-menu",
        ]
        .get(self.stage) else {
            return StepResult::Complete;
        };
        if self.capture_complete(captures, name) {
            return StepResult::Advance;
        }
        if self.step.started.is_none() {
            match self.stage {
                0 => {
                    c.close_palette();
                    c.start_mix(Some(Default::default()), 1024);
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
                        return StepResult::Pending;
                    }
                    c.request_flatten(Some(group), c.flatten_layer_name(group));
                }
                _ => {
                    let node = c.session().view_state().selected_layer.unwrap();
                    c.add_mask_and_open(node);
                    egui::Popup::open_id(ctx, egui::Id::unique("mask-preset-menu"));
                }
            }
            self.step.started = Some(Instant::now());
            return StepResult::Pending;
        }
        if self.stage == 1
            && !c
                .session
                .layer_document()
                .is_some_and(|d| d.layers.layers[0].provenance().is_some())
        {
            if !c.document_busy() && !c.messages.command.is_empty() {
                panic!("flatten snapshot failed: {}", c.messages.command);
            }
            return StepResult::Pending;
        }
        if !self.step.requested
            && settled
            && !c.document_busy()
            && self.step.started.unwrap().elapsed() > Duration::from_secs(1)
        {
            self.request_capture(ctx, captures, name);
        }
        StepResult::Pending
    }

    fn linked_masks(
        &mut self,
        ctx: &egui::Context,
        c: &mut Controls,
        settled: bool,
        image: &std::path::Path,
        captures: &Captures,
    ) -> StepResult {
        if self.stage == 2 {
            return StepResult::Complete;
        }
        let name = ["image-mask", "layer-coverage-mask"][self.stage];
        if self.capture_complete(captures, name) {
            if self.stage == 0 {
                let node = c.session().view_state().selected_layer.unwrap();
                c.action(UiAction::Request(CommandRequest::RemoveLayer { node }));
                c.request_layer_photo(LayerPhotoKind::Material, image.to_owned(), None);
            }
            return StepResult::Advance;
        }
        if !settled || c.batch.interactive_import.is_some() || c.session().snapshot().is_none() {
            return StepResult::Pending;
        }
        if self.step.started.is_none() {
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
                                adjustments: Default::default(),
                            },
                            op: MaskOp::Normal,
                            opacity: 1.0,
                        },
                    },
                }));
            }
            c.workspace.mix.mask_view = Some(node);
            c.workspace.mix.mask_item = Some(1);
            c.action(UiAction::Request(CommandRequest::SelectMap {
                map: MapKind::Albedo,
            }));
            c.action(UiAction::Request(CommandRequest::SetMode {
                mode: ViewMode::TwoD,
            }));
            self.step.started = Some(Instant::now());
        } else if c.workspace.mix.mask_view.is_none() {
            c.workspace.mix.mask_view = c.session().view_state().selected_layer;
            c.workspace.mix.mask_item = Some(1);
        } else if !self.step.requested
            && self
                .step
                .started
                .is_some_and(|t| t.elapsed() > Duration::from_millis(800))
        {
            self.request_capture(ctx, captures, name);
        }
        StepResult::Pending
    }
}

/// The layer's mask as three items: Cavities, Noise (Perlin) multiplied at 70%,
/// then Levels.
/// README Mix gallery stages. An empty name waits for the gallery photo layer.
const GALLERY: [&str; 10] = [
    "gallery-start",
    "",
    "blend-base",
    "blend-normal",
    "blend-multiply",
    "blend-overlay",
    "blend-height-add",
    "",
    "hero",
    "mix-model",
];

/// The gallery photo layer's name in the hero.
const GALLERY_LAYER: &str = "Red brick";

/// A 3D view of `mesh` from `camera`, with displacement and no split.
/// `light` turns the environment, in degrees.
fn gallery_view(c: &mut Controls, mesh: PreviewMesh, camera: Camera, light: f32) {
    c.preview.split_view = false;
    c.preview.revision += 1;
    // The default Studio lighting over a neutral gradient keeps the focus on the material.
    c.library.settings.viewport.background = texelith_gpu::pbr::Background::Gradient;
    c.preview.environment_rotation = light;
    for request in [
        CommandRequest::SelectMap {
            map: MapKind::Albedo,
        },
        CommandRequest::SetMode {
            mode: ViewMode::ThreeD,
        },
        CommandRequest::SetMesh { mesh },
        CommandRequest::SetCamera { camera },
        CommandRequest::SetDisplacement {
            displacement: Displacement {
                enabled: true,
                strength: 0.06,
                ..Default::default()
            },
        },
    ] {
        c.action(UiAction::Request(request));
    }
    c.preview.fit_pending = false;
}

/// Moss-green strokes with a little raised relief, across the UV square.
fn gallery_paint(c: &mut Controls) {
    c.inspectors.paint = PaintSettings {
        color: [0x4f, 0x6e, 0x24].map(egui::ecolor::linear_f32_from_gamma_u8),
        color_on: true,
        height_on: true,
        height_mode: HeightPaintMode::Raise,
        height_delta: 0.06,
        ..Default::default()
    };
    c.set_brush(Brush {
        radius: 0.07,
        hardness: 0.3,
        opacity: 0.85,
        mode: MaskMode::Replace,
        dynamics: Default::default(),
    })
    .expect("gallery brush settings are valid");
    let strokes: [&[[f32; 2]]; 2] = [
        &[
            [0.12, 0.70],
            [0.30, 0.62],
            [0.48, 0.66],
            [0.66, 0.58],
            [0.86, 0.62],
        ],
        &[[0.18, 0.28], [0.34, 0.36], [0.52, 0.30], [0.70, 0.38]],
    ];
    for stroke in strokes {
        c.paint_at(stroke[0], PaintPhase::Begin);
        for uv in &stroke[1..] {
            c.paint_at(*uv, PaintPhase::Append);
        }
        c.paint_at(*stroke.last().unwrap(), PaintPhase::End);
    }
}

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
        color_on: true,
        ..Default::default()
    };
    c.set_brush(Brush {
        radius: 0.085,
        hardness: 0.25,
        opacity: 0.72,
        mode: MaskMode::Replace,
        dynamics: Default::default(),
    })
    .expect("gallery brush settings are valid");

    c.paint_at([0.32, 0.34], PaintPhase::Begin);
    for uv in [[0.39, 0.30], [0.46, 0.29], [0.53, 0.31], [0.59, 0.36]] {
        c.paint_at(uv, PaintPhase::Append);
    }
    c.paint_at([0.59, 0.36], PaintPhase::End);
}
