//! The Mix daily loop (A-1) on CC0 photos: the one-click masked layer, every
//! generator preset on brick and rock on the plane and on a rounded cube, an
//! Adjust layer, Quick ground, and one preset on a 2 m and a 6 m plane.
//!
//! `--snapshot-daily-loop <part> --input <brick photo> --ui-snapshot <dir>`,
//! where the part is `brick`, `rock`, `misc`, `cube` or `all`. The stall
//! deadline restarts at every capture, so `all` runs in one go. The rock wall
//! is `rock_wall_08_diff_2k.jpg` next to the input.
use super::*;

/// The stages of a `--snapshot-daily-loop` part.
pub(super) fn part(name: &str) -> std::ops::Range<usize> {
    match name {
        "brick" => 0..ROCK,
        "rock" => ROCK..QUICK,
        "misc" => QUICK..CUBE,
        "cube" => CUBE..DAILY_LOOP_CAPTURES,
        _ => 0..DAILY_LOOP_CAPTURES,
    }
}

const PRESET_COUNT: usize = 8;
const PRESETS: [GeneratorPreset; PRESET_COUNT] = GeneratorPreset::ALL;

/// Stage layout: two flow captures, then each preset on brick, on rock and
/// on the cube, with the Adjust, Quick ground and scale captures between.
const BRICK: usize = 2;
const ROCK: usize = BRICK + PRESET_COUNT;
const ADJUST: usize = ROCK + PRESET_COUNT;
const QUICK: usize = ADJUST + 2;
const SCALE: usize = QUICK + 1;
const CUBE: usize = SCALE + 2;
pub(super) const DAILY_LOOP_CAPTURES: usize = CUBE + PRESET_COUNT;

fn name(stage: usize) -> String {
    match stage {
        0 => "dl-masked-armed".into(),
        1 => "dl-masked-open".into(),
        s if s < ROCK => format!("dl-plane-brick-{}", PRESETS[s - BRICK].id()),
        s if s < ADJUST => format!("dl-plane-rock-{}", PRESETS[s - ROCK].id()),
        s if s == ADJUST => "dl-adjust-before".into(),
        s if s == ADJUST + 1 => "dl-adjust-after".into(),
        s if s == QUICK => "dl-quick-ground".into(),
        s if s == SCALE => "dl-scale-plane-2m".into(),
        s if s == SCALE + 1 => "dl-scale-plane-6m".into(),
        s => format!("dl-cube-brick-{}", PRESETS[s - CUBE].id()),
    }
}

/// What each preset paints: a plain solid in a fitting colour.
pub(super) fn generator_solid(preset: GeneratorPreset) -> SolidValues {
    let (albedo, roughness, metallic) = match preset {
        GeneratorPreset::EdgeWear => ([0.46, 0.38, 0.31], 0.55, 0.0),
        GeneratorPreset::DirtInCavities => ([0.05, 0.038, 0.026], 0.92, 0.0),
        GeneratorPreset::DustOnTop => ([0.42, 0.4, 0.36], 0.95, 0.0),
        GeneratorPreset::RustPatches => ([0.3, 0.1, 0.035], 0.85, 0.0),
        GeneratorPreset::Leaks => ([0.025, 0.022, 0.018], 0.7, 0.0),
        GeneratorPreset::WetPuddles => ([0.02, 0.022, 0.025], 0.04, 0.0),
        GeneratorPreset::MossInCrevices => ([0.07, 0.15, 0.025], 0.9, 0.0),
        GeneratorPreset::SnowOnTop => ([0.86, 0.88, 0.92], 0.55, 0.0),
    };
    SolidValues {
        albedo,
        roughness,
        metallic,
        height: 0.5,
    }
}

/// A rounded box with each face in its own cell of a 3 x 2 UV atlas, so the
/// baked mesh maps of every face have their own texels.
pub(super) fn rounded_cube_obj() -> String {
    let (half, inner, steps) = (0.58f32, 0.4f32, 24u32);
    let mut obj = String::from("# Rounded cube for the daily-loop snapshots\n");
    let faces: [([f32; 3], [f32; 3], [f32; 3]); 6] = [
        ([0., 0., 1.], [1., 0., 0.], [0., 1., 0.]),
        ([0., 0., -1.], [-1., 0., 0.], [0., 1., 0.]),
        ([1., 0., 0.], [0., 0., -1.], [0., 1., 0.]),
        ([-1., 0., 0.], [0., 0., 1.], [0., 1., 0.]),
        ([0., 1., 0.], [1., 0., 0.], [0., 0., -1.]),
        ([0., -1., 0.], [1., 0., 0.], [0., 0., 1.]),
    ];
    let mut base = 1;
    for (face, (n, t, b)) in faces.into_iter().enumerate() {
        let cell = [(face % 3) as f32 / 3.0, (face / 3) as f32 / 2.0];
        let pad = 0.012;
        for j in 0..=steps {
            for i in 0..=steps {
                let (fu, fv) = (i as f32 / steps as f32, j as f32 / steps as f32);
                let x = half * (2.0 * fu - 1.0);
                let y = half * (2.0 * fv - 1.0);
                let p: [f32; 3] = std::array::from_fn(|k| n[k] * half + t[k] * x + b[k] * y);
                let q = p.map(|v| v.clamp(-inner, inner));
                let d: [f32; 3] = std::array::from_fn(|k| p[k] - q[k]);
                let length = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt().max(1e-6);
                let normal = d.map(|v| v / length);
                let position: [f32; 3] = std::array::from_fn(|k| q[k] + (half - inner) * normal[k]);
                let u = cell[0] + pad + fu * (1.0 / 3.0 - 2.0 * pad);
                let v = cell[1] + pad + (1.0 - fv) * (0.5 - 2.0 * pad);
                obj += &format!(
                    "v {} {} {}\nvn {} {} {}\nvt {u} {}\n",
                    position[0],
                    position[1],
                    position[2],
                    normal[0],
                    normal[1],
                    normal[2],
                    1.0 - v
                );
            }
        }
        let row = steps + 1;
        for j in 0..steps {
            for i in 0..steps {
                let a = base + j * row + i;
                let (b, c, d) = (a + 1, a + row, a + row + 1);
                obj += &format!("f {a}/{a}/{a} {b}/{b}/{b} {d}/{d}/{d}\n");
                obj += &format!("f {a}/{a}/{a} {d}/{d}/{d} {c}/{c}/{c}\n");
            }
        }
        base += row * row;
    }
    obj
}

/// A greyscale height map from a photo's luminance, written beside it, so a
/// CC0 diffuse photo becomes a small PBR set for Quick ground.
fn height_from_photo(photo: &std::path::Path, out: &std::path::Path) {
    let bytes = std::fs::read(photo).expect("read the set photo");
    let image = texelith_io::decode_bytes(&bytes, texelith_io::ColorIntent::PhotoSrgb)
        .expect("decode the set photo");
    let grey: Vec<u8> = image
        .rgba8
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| {
            let l = 0.2126 * f32::from(p[0]) + 0.7152 * f32::from(p[1]) + 0.0722 * f32::from(p[2]);
            l.round().clamp(0.0, 255.0) as u8
        })
        .flat_map(|l| [l, l, l])
        .collect();
    let png = texelith_io::encoders::encode_png8(
        image.width,
        image.height,
        texelith_io::encoders::PngChannels::Rgb,
        texelith_io::encoders::PngColorIntent::Linear,
        &grey,
    )
    .expect("encode the height map");
    std::fs::write(out, png).expect("write the height map");
}

impl Driver {
    pub(super) fn daily_loop(
        &mut self,
        ctx: &egui::Context,
        c: &mut Controls,
        settled: bool,
        config: &Config,
        captures: &Captures,
    ) -> StepResult {
        let part = part(config.snapshot_daily_loop.as_deref().unwrap_or("all"));
        let stage = part.start + self.stage;
        if stage >= part.end {
            return StepResult::Complete;
        }
        let name = name(stage);
        if self.capture_complete(captures, &name) {
            // Each capture restarts the harness's stall deadline.
            self.last_capture_at = Some(Instant::now());
            return if stage + 1 == part.end {
                StepResult::Complete
            } else {
                StepResult::Advance
            };
        }
        if !settled || c.document_busy() || c.library.smart.busy() {
            return StepResult::Pending;
        }
        let folder = config
            .ui_snapshot
            .clone()
            .unwrap_or_else(std::env::temp_dir);
        let brick = config.input.clone().expect("--input brick photo");
        let rock = brick.with_file_name("rock_wall_08_diff_2k.jpg");
        let layer_count = c
            .session()
            .layer_document()
            .map_or(0, |d| d.layers.layers.len());
        if self.step.started.is_none() {
            match stage {
                0 | ROCK | QUICK => match self.sub_step {
                    0 => {
                        c.start_screen = false;
                        c.close_palette();
                        c.activate_document(crate::controls::DocumentFamily::Mix);
                        c.action(UiAction::Request(CommandRequest::SetWorkspace {
                            mode: WorkspaceMode::Mix,
                        }));
                        c.start_mix(None, 1024);
                        if stage != QUICK {
                            let photo = if stage == ROCK { &rock } else { &brick };
                            c.request_layer_photo(LayerPhotoKind::Material, photo.clone(), None);
                        }
                        self.daily_layer = None;
                        self.sub_step = 1;
                        return StepResult::Pending;
                    }
                    _ if stage != QUICK && (layer_count != 1 || c.mix_needs_material()) => {
                        return StepResult::Pending;
                    }
                    _ => {
                        self.sub_step = 0;
                        self.view_plane(c, 2.0);
                        if stage == 0 {
                            c.workspace.library_open = Some(true);
                            c.arm_masked_add(GeneratorPreset::EdgeWear);
                        } else if stage == ROCK {
                            self.add_preset(c, PRESETS[0]);
                        } else {
                            self.build_quick_ground(c, &brick, &rock, &folder);
                        }
                    }
                },
                1 => {
                    // The armed add wraps this plain solid add.
                    c.action(UiAction::Request(CommandRequest::AddMaterialSolid {
                        values: generator_solid(GeneratorPreset::EdgeWear),
                    }));
                    self.daily_layer = c.session.view_state().selected_layer;
                    c.workspace.library_open = Some(false);
                }
                s if (BRICK..ADJUST).contains(&s) => {
                    let preset = PRESETS[(s - BRICK) % PRESET_COUNT];
                    if s == BRICK {
                        c.workspace.mix.mask_view = None;
                    }
                    self.add_preset(c, preset);
                }
                s if s == ADJUST => self.remove_daily_layer(c),
                s if s == ADJUST + 1 => {
                    c.action(UiAction::Request(CommandRequest::AddAdjustLayer {
                        settings: AdjustSettings {
                            // Warmer, richer and a little shinier: a damp look.
                            colour: Some(AlbedoAdjustment {
                                tint: [1.0, 0.9, 0.78],
                                saturation: 1.35,
                                brightness: 0.03,
                                ..Default::default()
                            }),
                            roughness: Some((RoughnessOp::Offset, -0.22)),
                            height: None,
                        },
                    }));
                    self.daily_layer = c.session.view_state().selected_layer;
                }
                s if s == SCALE => self.view_plane(c, 2.0),
                s if s == SCALE + 1 => self.view_plane(c, 6.0),
                s if s == CUBE => match self.sub_step {
                    0 => {
                        c.start_screen = false;
                        c.close_palette();
                        let path = folder.join("rounded-cube.obj");
                        std::fs::write(&path, rounded_cube_obj()).expect("write the cube");
                        let mesh = c.locator(path);
                        c.action(UiAction::Request(CommandRequest::NewModel {
                            mesh,
                            extent: Extent::new(1024, 1024).unwrap(),
                        }));
                        self.daily_layer = None;
                        self.sub_step = 1;
                        return StepResult::Pending;
                    }
                    1 => {
                        if !matches!(
                            c.workspace.mix.model.bake_status,
                            Some(texelith_gpu::mesh_maps::ModelBakeStatus::Ready { .. })
                        ) {
                            return StepResult::Pending;
                        }
                        c.request_layer_photo(LayerPhotoKind::Material, brick.clone(), None);
                        self.sub_step = 2;
                        return StepResult::Pending;
                    }
                    _ => {
                        let Some((node, _)) = c.selected_model_placement() else {
                            return StepResult::Pending;
                        };
                        self.sub_step = 0;
                        c.action(UiAction::Change {
                            address: ParameterAddress {
                                node,
                                parameter: ParameterId::HeightBlend,
                            },
                            value: ParameterValue::Bool(false),
                        });
                        self.view_cube(c);
                        self.add_preset(c, PRESETS[0]);
                    }
                },
                s => self.add_preset(c, PRESETS[s - CUBE]),
            }
            self.step.started = Some(Instant::now());
            return StepResult::Pending;
        }
        if !c.messages.command.is_empty() {
            self.failures
                .push(format!("{name}: {}", c.messages.command.clone()));
            c.messages.command.clear();
        }
        let current = c.session.snapshot().map(|s| s.generation);
        let rendered = c.thumbnail_generation(MapKind::Albedo) == current;
        let waited = self
            .step
            .started
            .is_some_and(|t| t.elapsed() > Duration::from_millis(1000));
        if !self.step.requested && rendered && waited {
            self.request_capture(ctx, captures, name);
        }
        StepResult::Pending
    }

    fn view_plane(&mut self, c: &mut Controls, size: f32) {
        c.workspace.inspector_open = Some(true);
        c.workspace.library_open = Some(false);
        c.preview.split_view = false;
        c.action(UiAction::Request(CommandRequest::SetMesh {
            mesh: PreviewMesh::Plane,
        }));
        c.action(UiAction::Request(CommandRequest::SetPreviewSetup {
            setup: PreviewSetup {
                plane_size: size,
                double_sided: false,
            },
        }));
        c.action(UiAction::Request(CommandRequest::SetMode {
            mode: ViewMode::ThreeD,
        }));
        c.action(UiAction::Request(CommandRequest::SelectMap {
            map: MapKind::Albedo,
        }));
        // The same close view on every plane size: features per metre compare
        // directly between the 2 m and 6 m captures.
        let _ = size;
        c.action(UiAction::Request(CommandRequest::SetCamera {
            camera: Camera {
                yaw: 0.0,
                pitch: 0.7,
                distance: 1.25,
                ..Default::default()
            },
        }));
    }

    fn view_cube(&mut self, c: &mut Controls) {
        c.preview.split_view = false;
        c.workspace.library_open = Some(false);
        c.action(UiAction::Request(CommandRequest::SetMode {
            mode: ViewMode::ThreeD,
        }));
        c.action(UiAction::Request(CommandRequest::SetCamera {
            camera: Camera {
                yaw: 0.65,
                pitch: 0.5,
                distance: 3.2,
                ..Default::default()
            },
        }));
    }

    fn remove_daily_layer(&mut self, c: &mut Controls) {
        if let Some(node) = self.daily_layer.take()
            && c.session
                .layer_document()
                .is_some_and(|d| d.layers.layer(LayerId(node.0)).is_some())
        {
            c.action(UiAction::Request(CommandRequest::RemoveLayer { node }));
        }
        // Keep new layers on top of the base.
        let base = c
            .session
            .layer_document()
            .and_then(|d| d.layers.layers.first().map(|l| l.id.node()));
        c.action(UiAction::Request(CommandRequest::SelectLayer {
            node: base,
        }));
    }

    /// Replace the previous preset layer with a masked solid of `preset`.
    fn add_preset(&mut self, c: &mut Controls, preset: GeneratorPreset) {
        self.remove_daily_layer(c);
        c.arm_masked_add(preset);
        c.action(UiAction::Request(CommandRequest::AddMaterialSolid {
            values: generator_solid(preset),
        }));
        self.daily_layer = c.session.view_state().selected_layer;
        c.workspace.mix.mask_view = None;
        c.workspace.mix.open_masked = false;
    }

    /// Quick ground from two CC0 photos turned into small sets (photo plus
    /// a luminance height), with puddles and dirt.
    fn build_quick_ground(
        &mut self,
        c: &mut Controls,
        brick: &std::path::Path,
        rock: &std::path::Path,
        folder: &std::path::Path,
    ) {
        let set = |photo: &std::path::Path, name: &str| {
            let height = folder.join(format!("{name}_height.png"));
            height_from_photo(photo, &height);
            SurfaceMaps {
                albedo: Some(photo.to_path_buf()),
                height: Some(height),
                ..Default::default()
            }
        };
        let job = crate::library::templates::Decode::new(
            vec![
                crate::library::templates::Source::Set(Box::new(set(rock, "rock"))),
                crate::library::templates::Source::Set(Box::new(set(brick, "brick"))),
            ],
            vec!["Rock wall 08".into(), "Red brick 03".into()],
            Extent::new(1024, 1024).unwrap(),
            WorldScale::new(c.surface_tile_metres()),
            false,
        );
        match job.run() {
            Ok(decoded) => {
                c.finish_quick_ground(decoded);
                self.daily_layer = c.session.view_state().selected_layer;
            }
            Err(error) => self.failures.push(format!("quick ground: {error}")),
        }
    }
}
