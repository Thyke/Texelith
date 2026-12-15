//! Viewport tone mapping, the PBR validator, white balance and triplanar
//! projection, on one CC0 photo: the Material module first, then a Model
//! document in Mix.
use super::*;

const NAMES: [&str; 11] = [
    "tonemap-standard",
    "tonemap-standard-plus-1-5ev",
    "tonemap-aces-plus-1-5ev",
    "tonemap-neutral-plus-1-5ev",
    "validate-2d-overexposed",
    "validate-3d-overexposed",
    "white-balance-before",
    "white-balance-after",
    "triplanar-uv",
    "triplanar-hard",
    "triplanar-soft",
];

/// The photo under a warm cast (linear gain), plus the UV of its most neutral
/// mid-grey pixel (the mortar on the brick photo), which the pick then uses.
fn tinted_copy(
    photo: &std::path::Path,
    folder: &std::path::Path,
) -> (std::path::PathBuf, [f32; 2]) {
    const TINT: [f32; 3] = [1.3, 1.0, 0.65];
    let bytes = std::fs::read(photo).expect("read the snapshot photo");
    let image = texelith_io::decode_bytes(&bytes, texelith_io::ColorIntent::PhotoSrgb)
        .expect("decode the snapshot photo");
    let (width, height) = (image.width as usize, image.height as usize);
    let pixels = image.rgba8.as_chunks::<4>().0;
    let mut best = (f32::MAX, [0.25; 2]);
    // Away from the borders and the centre, where the seamless blend works.
    for y in (height / 10..height * 4 / 10).step_by(4) {
        for x in (width / 10..width * 4 / 10).step_by(4) {
            let p = pixels[y * width + x].map(f32::from);
            let (max, min) = (p[0].max(p[1]).max(p[2]), p[0].min(p[1]).min(p[2]));
            let value = max / 255.;
            if (0.45..0.85).contains(&value) && (max - min) / max < best.0 {
                best = (
                    (max - min) / max,
                    [
                        (x as f32 + 0.5) / width as f32,
                        (y as f32 + 0.5) / height as f32,
                    ],
                );
            }
        }
    }
    let encode = |code: u8, gain: f32| {
        let v = f32::from(code) / 255.;
        let linear = if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        };
        let l = (linear * gain).min(1.);
        let s = if l <= 0.0031308 {
            l * 12.92
        } else {
            1.055 * l.powf(1. / 2.4) - 0.055
        };
        (s * 255.).round() as u8
    };
    let rgb: Vec<u8> = pixels
        .iter()
        .flat_map(|p| [0, 1, 2].map(|c| encode(p[c], TINT[c])))
        .collect();
    let png = texelith_io::encoders::encode_png8(
        image.width,
        image.height,
        texelith_io::encoders::PngChannels::Rgb,
        texelith_io::encoders::PngColorIntent::Srgb,
        &rgb,
    )
    .expect("encode the tinted photo");
    let path = folder.join("tinted-photo.png");
    std::fs::write(&path, png).expect("write the tinted photo");
    (path, best.1)
}

pub(super) const QUICK_WINS_CAPTURES: usize = NAMES.len();

/// A UV sphere OBJ: one island whose UVs pinch at the poles and meet at a
/// longitude seam, which is what triplanar projection hides.
fn sphere_obj() -> String {
    let (segments, rings) = (64, 32);
    let mut obj = String::from("# UV sphere for the triplanar snapshot\n");
    for ring in 0..=rings {
        let v = ring as f32 / rings as f32;
        let lat = (v - 0.5) * std::f32::consts::PI;
        for segment in 0..=segments {
            let u = segment as f32 / segments as f32;
            let lon = u * std::f32::consts::TAU;
            let (x, y, z) = (lat.cos() * lon.cos(), lat.sin(), -lat.cos() * lon.sin());
            obj += &format!("v {x} {y} {z}\nvn {x} {y} {z}\nvt {u} {v}\n");
        }
    }
    let columns = segments + 1;
    for ring in 0..rings {
        for segment in 0..segments {
            let a = ring * columns + segment + 1;
            let (b, c, d) = (a + 1, a + columns, a + columns + 1);
            obj += &format!("f {a}/{a}/{a} {b}/{b}/{b} {d}/{d}/{d}\n");
            obj += &format!("f {a}/{a}/{a} {d}/{d}/{d} {c}/{c}/{c}\n");
        }
    }
    obj
}

/// The photo pushed 2.5 stops brighter, so its highlights blow out the way an
/// overexposed capture does. Written next to the snapshots.
fn overexposed_copy(photo: &std::path::Path, folder: &std::path::Path) -> std::path::PathBuf {
    let bytes = std::fs::read(photo).expect("read the snapshot photo");
    let image = texelith_io::decode_bytes(&bytes, texelith_io::ColorIntent::PhotoSrgb)
        .expect("decode the snapshot photo");
    let gain = 2f32.powf(2.5);
    let rgb: Vec<u8> = image
        .rgba8
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|p| {
            [p[0], p[1], p[2]].map(|code| {
                let v = f32::from(code) / 255.;
                let linear = if v <= 0.04045 {
                    v / 12.92
                } else {
                    ((v + 0.055) / 1.055).powf(2.4)
                };
                let l = (linear * gain).min(1.);
                let s = if l <= 0.0031308 {
                    l * 12.92
                } else {
                    1.055 * l.powf(1. / 2.4) - 0.055
                };
                (s * 255.).round() as u8
            })
        })
        .collect();
    let png = texelith_io::encoders::encode_png8(
        image.width,
        image.height,
        texelith_io::encoders::PngChannels::Rgb,
        texelith_io::encoders::PngColorIntent::Srgb,
        &rgb,
    )
    .expect("encode the overexposed photo");
    let path = folder.join("overexposed-photo.png");
    std::fs::write(&path, png).expect("write the overexposed photo");
    path
}

impl Driver {
    pub(super) fn quick_wins(
        &mut self,
        ctx: &egui::Context,
        c: &mut Controls,
        settled: bool,
        config: &Config,
        captures: &Captures,
    ) -> StepResult {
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
        let folder = config
            .ui_snapshot
            .clone()
            .unwrap_or_else(std::env::temp_dir);
        let display = |c: &mut Controls, mode, exposure| {
            c.library.settings.viewport.tone_mapping = mode;
            c.library.settings.viewport.exposure = exposure;
            c.preview.revision += 1;
        };
        let three_d = |c: &mut Controls| {
            c.preview.split_view = false;
            c.action(UiAction::Request(CommandRequest::SetMode {
                mode: ViewMode::ThreeD,
            }));
        };
        if self.step.started.is_none() {
            use texelith_gpu::pbr::ToneMapping;
            match self.stage {
                0 => {
                    if !c.session.has_document() {
                        return StepResult::Pending;
                    }
                    c.start_screen = false;
                    c.close_palette();
                    c.library.settings.viewport.background =
                        texelith_gpu::pbr::Background::Environment;
                    c.preview.background_visible = true;
                    c.action(UiAction::Request(CommandRequest::SelectMap {
                        map: MapKind::Albedo,
                    }));
                    c.action(UiAction::Request(CommandRequest::SetMesh {
                        mesh: PreviewMesh::Sphere,
                    }));
                    three_d(c);
                    display(c, ToneMapping::Standard, 0.);
                }
                1 => display(c, ToneMapping::Standard, 1.5),
                2 => display(c, ToneMapping::AcesFilmic, 1.5),
                3 => display(c, ToneMapping::Neutral, 1.5),
                4 => match self.quick_document {
                    None => {
                        display(c, ToneMapping::Standard, 0.);
                        self.quick_document = Some(c.projects.document_id);
                        let photo = config.input.clone().expect("--input photo");
                        c.open_image(overexposed_copy(&photo, &folder));
                        return StepResult::Pending;
                    }
                    Some(id) if id == c.projects.document_id || !c.session.has_document() => {
                        return StepResult::Pending;
                    }
                    Some(_) => {
                        c.validate = true;
                        c.preview.split_view = false;
                        c.action(UiAction::Request(CommandRequest::SetMode {
                            mode: ViewMode::TwoD,
                        }));
                        c.action(UiAction::Request(CommandRequest::SelectMap {
                            map: MapKind::Albedo,
                        }));
                    }
                },
                5 => {
                    c.action(UiAction::Request(CommandRequest::SetMesh {
                        mesh: PreviewMesh::Sphere,
                    }));
                    three_d(c);
                }
                // The tinted photo in 2D albedo, its gain still at one.
                6 => match self.sub_step {
                    0 => {
                        c.validate = false;
                        self.quick_document = Some(c.projects.document_id);
                        let photo = config.input.clone().expect("--input photo");
                        let (path, uv) = tinted_copy(&photo, &folder);
                        self.quick_pick = Some(uv);
                        c.open_image(path);
                        self.sub_step = 1;
                        return StepResult::Pending;
                    }
                    _ => {
                        if self.quick_document == Some(c.projects.document_id)
                            || !c.session.has_document()
                        {
                            return StepResult::Pending;
                        }
                        self.sub_step = 0;
                        c.preview.split_view = false;
                        c.workspace.inspector_open = Some(true);
                        c.action(UiAction::Request(CommandRequest::SetMode {
                            mode: ViewMode::TwoD,
                        }));
                        c.action(UiAction::Request(CommandRequest::SelectMap {
                            map: MapKind::Albedo,
                        }));
                    }
                },
                // The neutral-grey pick through the real canvas-pick path.
                7 => {
                    let Some(snapshot) = c.session.snapshot() else {
                        return StepResult::Pending;
                    };
                    let Some(&output) = snapshot
                        .graph
                        .material_outputs()
                        .and_then(|m| m.get(&MapKind::Albedo))
                    else {
                        return StepResult::Pending;
                    };
                    c.inspectors.canvas_pick = Some(crate::workspace::color_picker::CanvasPick {
                        id: crate::workspace::white_balance::pick_id(),
                        click_frame: ctx.cumulative_frame_nr(),
                        generation: snapshot.generation,
                        revision: c.session.document_revision(),
                        output,
                        uv: self.quick_pick.expect("tinted photo pick"),
                        context: ctx.clone(),
                    });
                }
                8 => match self.sub_step {
                    0 => {
                        c.validate = false;
                        let mesh = folder.join("uv-sphere.obj");
                        std::fs::write(&mesh, sphere_obj()).expect("write the snapshot sphere");
                        c.activate_document(crate::controls::DocumentFamily::Mix);
                        c.action(UiAction::Request(CommandRequest::SetWorkspace {
                            mode: WorkspaceMode::Mix,
                        }));
                        c.drop_paths(vec![mesh]);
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
                        let photo = config.input.clone().expect("--input photo");
                        c.request_layer_photo(LayerPhotoKind::Material, photo, None);
                        self.sub_step = 2;
                        return StepResult::Pending;
                    }
                    _ => {
                        let Some((node, _)) = c.selected_model_placement() else {
                            return StepResult::Pending;
                        };
                        // Full coverage: the photo, not the base, fills the sphere.
                        c.action(UiAction::Change {
                            address: ParameterAddress {
                                node,
                                parameter: ParameterId::HeightBlend,
                            },
                            value: ParameterValue::Bool(false),
                        });
                        three_d(c);
                        c.action(UiAction::Request(CommandRequest::SetCamera {
                            camera: Camera {
                                yaw: 0.5,
                                pitch: 0.85,
                                distance: 4.6,
                                ..Default::default()
                            },
                        }));
                    }
                },
                stage => {
                    let Some((node, mut placement)) = c.selected_model_placement() else {
                        return StepResult::Pending;
                    };
                    placement.projection = Projection::Box {
                        scale: 1.6,
                        rotation: [0.; 3],
                        seam_softness: if stage == 9 { 0. } else { 0.5 },
                    };
                    c.action(UiAction::Change {
                        address: ParameterAddress {
                            node,
                            parameter: ParameterId::LayerPlacement,
                        },
                        value: ParameterValue::Placement(placement),
                    });
                }
            }
            self.step.started = Some(Instant::now());
            return StepResult::Pending;
        }
        let current = c.session.snapshot().map(|s| s.generation);
        let validated = match self.stage {
            4 | 5 => c.validation.is_some_and(|v| Some(v.generation) == current),
            7 => {
                c.white_balance_source().is_some_and(|(_, g)| g != [1.0; 3])
                    && c.thumbnail_generation(MapKind::Albedo) == current
            }
            6.. => c.thumbnail_generation(MapKind::Albedo) == current,
            _ => true,
        };
        let waited = self
            .step
            .started
            .is_some_and(|t| t.elapsed() > Duration::from_millis(1500));
        if !self.step.requested && validated && waited {
            self.request_capture(ctx, captures, name);
        }
        StepResult::Pending
    }
}
