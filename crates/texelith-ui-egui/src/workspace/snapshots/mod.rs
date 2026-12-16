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

mod blend_modes;
mod daily_loop;
mod gallery;
mod mix;
mod pack;
mod paint;
mod panel_clicks;
mod quick_wins;
mod studio;
mod trim;
mod trim_gallery;
mod viewport;

use gallery::{GALLERY, paint_moss, snapshot_mask_stack};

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
    GalleryPack,
    GalleryTrim,
    QuickWins,
    Pack,
    DailyLoop,
    Trim,
}

struct Scenario {
    steps: Vec<ScenarioKind>,
}

type ScenarioFlag = (fn(&Config) -> bool, ScenarioKind, usize);

impl Scenario {
    fn from_config(config: &Config) -> Self {
        use ScenarioKind::*;
        // --snapshot-daily-loop <part> (A-1).
        if let Some(part) = &config.snapshot_daily_loop {
            return Self {
                steps: vec![DailyLoop; daily_loop::part(part).len()],
            };
        }
        // In precedence order, matching the CLI selectors for the Studio harness.
        const FLAGS: &[ScenarioFlag] = &[
            (|c| c.gallery_pack.is_some(), GalleryPack, 1),
            (
                |c| c.gallery_trim.is_some(),
                GalleryTrim,
                trim_gallery::STAGES,
            ),
            (|c| c.snapshot_trim, Trim, trim::STAGES),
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
            (
                |c| c.snapshot_quick_wins,
                QuickWins,
                quick_wins::QUICK_WINS_CAPTURES,
            ), // --snapshot-quick-wins
            (|c| c.snapshot_pack.is_some(), Pack, pack::PACK_CAPTURES), // --snapshot-pack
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
    /// The document the quick-wins scenario replaces with its overexposed photo.
    quick_document: Option<u64>,
    /// Where the quick-wins scenario picks neutral grey on its tinted photo.
    quick_pick: Option<[f32; 2]>,
    /// The layer the daily-loop scenario replaces at each preset step.
    daily_layer: Option<NodeId>,
    /// The Pack scenario's export folder, next to its generated inputs.
    pack_output: Option<std::path::PathBuf>,
}

impl Driver {
    #[cfg(feature = "harness")]
    pub(crate) fn inject_input(&mut self, input: &mut egui::RawInput) {
        if let Some(event) = self.library_input.pop_front() {
            input.events.push(event);
            // Scripted pointer input acts as a person at the focused window
            // would; brushes ignore input while the window is unfocused.
            input.focused = true;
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
                | QuickWins
                | Pack
                | GalleryPack
                | GalleryTrim
                | DailyLoop
                | Trim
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
            GalleryPack => {
                self.gallery_pack(ctx, c, config.gallery_pack.as_deref().unwrap(), captures)
            }
            GalleryTrim => self.gallery_trim(ctx, c, settled, config, captures),
            QuickWins => self.quick_wins(ctx, c, settled, config, captures),
            Pack => self.pack(ctx, c, config.snapshot_pack.as_deref().unwrap(), captures),
            DailyLoop => self.daily_loop(ctx, c, settled, config, captures),
            Trim => self.trim(ctx, c, settled, config, captures),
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
}
