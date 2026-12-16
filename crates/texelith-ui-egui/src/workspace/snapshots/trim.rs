use super::*;
use std::path::Path;

const PAINT_UV: [f32; 2] = [0.83, 0.78];
const PAINT_RGB: [u8; 3] = [226, 165, 84];
/// Where the 3D stroke starts and ends on the 4:1 Plane (B-6), clear of the
/// strip labels at the left edge.
const PLANE_STROKE: [[f32; 2]; 2] = [[0.42, 0.66], [0.62, 0.34]];
const PLANE_RGB: [u8; 3] = [40, 190, 220];

// Stages of the trim scenario, in capture order.
const NEW_MIX: usize = 0;
const CREATE: usize = 1;
const NORMAL_GUIDES: usize = 2;
const PLANE_GUIDES: usize = 3;
const PLANE_NO_SHADOWS: usize = 4;
const PLANE_PAINT: usize = 5;
const EXPORT: usize = 6;
const FLATTEN: usize = 7;
const FLATTENED_EXPORT: usize = 8;
pub(super) const STAGES: usize = 9;

/// A steep view of the whole 3D strip that fills most of the viewport's width.
fn strip_camera(c: &Controls, extent: Extent) -> Camera {
    let mut camera = c.session.view_state().camera;
    camera.yaw = 0.;
    camera.pitch = 0.95;
    let [width, depth] = PreviewSetup::aspect_axes(extent);
    let half = PreviewMesh::PLANE_HALF_EXTENT;
    let corners = [[-1., -1.], [1., -1.], [-1., 1.], [1., 1.]]
        .map(|[x, z]| [x * width * half, 0., z * depth * half]);
    camera.distance = 0.8
        * camera.framing_distance(
            corners,
            c.preview.aspect,
            c.library.settings.viewport.vertical_fov(),
        );
    camera
}

/// The shown 3D frame was drawn from the session's camera.
fn frame_uses_camera(c: &Controls, plane: &crate::compare::plane::PlaneView) -> bool {
    let camera = c.session.view_state().camera;
    let back = camera.orbit_axes()[2];
    (0..3)
        .all(|i| (camera.target[i] + back[i] * camera.distance - plane.camera.eye[i]).abs() < 1e-3)
}

/// The UVs of every committed sample on a paint layer.
fn painted_uvs(c: &Controls, node: NodeId) -> Vec<[f32; 2]> {
    let Some(snapshot) = c.session.snapshot() else {
        return Vec::new();
    };
    match snapshot.graph.material_node(node).map(|node| &node.params) {
        Some(MaterialNodeParams::PaintLayer { strokes, .. }) => strokes
            .iter()
            .flat_map(|stroke| stroke.stroke.points.iter().map(|point| point.uv))
            .collect(),
        _ => Vec::new(),
    }
}

fn inspect_export(folder: &Path, extent: Extent, trim: bool) -> String {
    let manifest: serde_json::Value =
        serde_json::from_slice(&std::fs::read(folder.join("assignment.json")).unwrap()).unwrap();
    let mut files = vec!["assignment.json".to_owned()];
    let mut painted_albedo = false;
    for output in manifest["outputs"].as_array().unwrap() {
        let file = output["file"].as_str().unwrap();
        let bytes = std::fs::read(folder.join(file)).unwrap();
        let (width, height) = if file.ends_with(".dds") {
            let header = texelith_io::encoders::read_dds_info(&bytes).unwrap();
            (header.width, header.height)
        } else if output["name"] == "height" {
            match texelith_io::decode_typed_bytes(&bytes, texelith_io::TypedIntent::Height).unwrap()
            {
                texelith_io::TypedImage::HeightU16 { width, height, .. }
                | texelith_io::TypedImage::HeightF32 { width, height, .. } => (width, height),
                texelith_io::TypedImage::NormalRgb8 { .. } => unreachable!("height export"),
            }
        } else {
            let image =
                texelith_io::decode_bytes(&bytes, texelith_io::ColorIntent::PhotoSrgb).unwrap();
            if output["name"] == "albedo" {
                let index = ((PAINT_UV[1] * image.height as f32) as usize * image.width as usize
                    + (PAINT_UV[0] * image.width as f32) as usize)
                    * 4;
                let rgb = &image.rgba8[index..index + 3];
                assert!(
                    rgb.iter()
                        .zip(PAINT_RGB)
                        .all(|(&actual, expected)| actual.abs_diff(expected) <= 2),
                    "paint must survive the rectangular export, got {rgb:?}",
                );
                painted_albedo = true;
            }
            (image.width, image.height)
        };
        assert_eq!(Extent { width, height }, extent, "{file}");
        files.push(format!("{file}  {width} × {height} px"));
    }
    assert!(
        painted_albedo,
        "the exported albedo must be checked for paint"
    );
    let sidecar = folder.join("trim-layout.json");
    if trim {
        let layout: serde_json::Value =
            serde_json::from_slice(&std::fs::read(sidecar).unwrap()).unwrap();
        assert_eq!(layout["strips"].as_array().unwrap().len(), 7);
        assert_eq!(layout["canvas"], serde_json::to_value(extent).unwrap());
        files.push("trim-layout.json".into());
    } else {
        assert!(!sidecar.is_file());
    }
    files.sort();
    files.join("\n") + "\n"
}

impl Driver {
    pub(super) fn trim(
        &mut self,
        ctx: &egui::Context,
        c: &mut Controls,
        settled: bool,
        config: &Config,
        captures: &Captures,
    ) -> StepResult {
        let extent = Extent {
            width: 2048,
            height: 512,
        };
        let root = config.ui_snapshot.as_ref().expect("capture directory");
        let destination = std::path::absolute(root.join(if self.stage == FLATTENED_EXPORT {
            "flattened-export"
        } else {
            "export"
        }))
        .unwrap();
        if self.step.started.is_none() {
            match self.stage {
                NEW_MIX => {
                    c.start_screen = false;
                    c.open_new_mix_dialog();
                    let draft = c.input.new_mix.as_mut().unwrap();
                    draft.name = "Workshop trims".into();
                    draft.aspect = 4;
                }
                CREATE => {
                    c.create_new_mix("Workshop trims", extent);
                    assert!(c.session.has_document(), "rectangular mix was not created");
                    let mut layout = TrimLayout::weighted(extent, &[2, 2, 3, 2, 3, 2, 3]).unwrap();
                    for (index, profile) in [
                        TrimProfile::Bevel,
                        TrimProfile::Bevel,
                        TrimProfile::Groove,
                        TrimProfile::Bevel,
                        TrimProfile::Chamfer,
                        TrimProfile::Bevel,
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        layout
                            .set_edge(
                                index,
                                StripEdge {
                                    profile,
                                    width: 10,
                                    depth: 0.16,
                                },
                            )
                            .unwrap();
                    }
                    c.build_trim_sheet(layout, false);
                    assert!(
                        c.has_trim_strips(),
                        "trim template failed: {}",
                        c.library.feedback
                    );
                    let strips: Vec<_> =
                        TrimLayout::authored(&c.session.layer_document().unwrap().layers)
                            .map(|(id, _, _)| id.node())
                            .collect();
                    let colors = [
                        [0.19, 0.075, 0.033],
                        [0.47, 0.30, 0.12],
                        [0.32, 0.39, 0.42],
                        [0.30, 0.19, 0.12],
                        [0.38, 0.42, 0.33],
                        [0.11, 0.13, 0.15],
                        [0.53, 0.49, 0.39],
                    ];
                    for (index, (&node, color)) in strips.iter().zip(colors).enumerate() {
                        let source = if index % 2 == 0 {
                            SurfaceSource::Noise(NoiseSurface {
                                colour_a: color.map(|v| v * 0.58),
                                colour_b: color,
                                scale: 9 + index as u32,
                                seed: index as u32 * 193 + 53,
                                height_amount: 0.14,
                                ..Default::default()
                            })
                        } else {
                            SurfaceSource::Solid(SolidValues {
                                albedo: color,
                                height: 0.53,
                                ..Default::default()
                            })
                        };
                        c.session.fill_trim_strip(node, source).unwrap();
                    }
                    c.sync_adapter();
                    c.render_revision += 1;
                    c.action(UiAction::Request(CommandRequest::SelectMap {
                        map: MapKind::Albedo,
                    }));
                }
                NORMAL_GUIDES => {
                    c.action(UiAction::Request(CommandRequest::SelectMap {
                        map: MapKind::Normal,
                    }));
                }
                // B-6: the strip on the rectangular 3D Plane with its guides.
                // A low, grazing key light casts the bevels' shadows across
                // the strips.
                PLANE_GUIDES => {
                    if self.sub_step == 0 {
                        c.action(UiAction::Request(CommandRequest::SelectMap {
                            map: MapKind::Albedo,
                        }));
                        c.action(UiAction::Request(CommandRequest::SetMode {
                            mode: ViewMode::ThreeD,
                        }));
                        // Grazing light across the strip boundaries, and more
                        // relief than the default so the bevels' shadows read.
                        let mut light = c.session.view_state().light.clone();
                        light.direction = [-0.35, 0.38, 0.85];
                        c.action(UiAction::Request(CommandRequest::SetLight { light }));
                        let mut displacement = c.session.view_state().displacement;
                        displacement.enabled = true;
                        displacement.strength = 0.25;
                        c.action(UiAction::Request(CommandRequest::SetDisplacement {
                            displacement,
                        }));
                        c.workspace.mix.trim_guides = true;
                        c.preview.fit_pending = true;
                        self.sub_step = 1;
                        return StepResult::Pending;
                    }
                    // F framed the strip at the 3D viewport's aspect; now look
                    // down more steeply.
                    if c.preview.fit_pending || c.inspectors.plane.is_none() {
                        return StepResult::Pending;
                    }
                    self.sub_step = 0;
                    let camera = strip_camera(c, extent);
                    c.action(UiAction::Request(CommandRequest::SetCamera { camera }));
                }
                // The same view without the directional shadow, for comparison.
                PLANE_NO_SHADOWS => {
                    c.library.settings.viewport.shadow_resolution =
                        texelith_gpu::pbr::ShadowResolution::Off;
                }
                // A stroke dragged across the Plane with the pointer, once the
                // brush dock has opened, the strip is framed again and the
                // viewport stopped moving.
                PLANE_PAINT => {
                    if self.sub_step == 0 {
                        c.library.settings.viewport.shadow_resolution =
                            texelith_gpu::pbr::ShadowResolution::default();
                        c.add_paint_layer();
                        c.inspectors.paint = PaintSettings {
                            color: PLANE_RGB.map(egui::ecolor::linear_f32_from_gamma_u8),
                            ..Default::default()
                        };
                        c.set_brush(Brush {
                            radius: 0.02,
                            hardness: 1.0,
                            opacity: 1.0,
                            mode: MaskMode::Replace,
                            dynamics: BrushDynamics::default(),
                        })
                        .unwrap();
                        self.sub_step = 1;
                        self.held_rect = None;
                        return StepResult::Pending;
                    }
                    let Some(plane) = c.inspectors.plane.filter(|_| settled) else {
                        return StepResult::Pending;
                    };
                    if self.held_rect != Some(plane.rect) {
                        self.held_rect = Some(plane.rect);
                        return StepResult::Pending;
                    }
                    if self.sub_step == 1 {
                        // Frame the strip in the narrower viewport.
                        let camera = strip_camera(c, extent);
                        c.action(UiAction::Request(CommandRequest::SetCamera { camera }));
                        self.sub_step = 2;
                        return StepResult::Pending;
                    }
                    if !frame_uses_camera(c, &plane) {
                        return StepResult::Pending;
                    }
                    self.sub_step = 0;
                    self.held_rect = None;
                    let [from, to] = PLANE_STROKE
                        .map(|uv| plane.screen(plane.point(uv)).expect("stroke end on screen"));
                    let button = |pos, pressed| egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    };
                    self.library_input
                        .extend([egui::Event::PointerMoved(from), button(from, true)]);
                    self.library_input.extend(
                        (1..=12).map(|i| egui::Event::PointerMoved(from.lerp(to, i as f32 / 12.))),
                    );
                    self.library_input.push_back(button(to, false));
                    // Captures are written at the end; the folder may not exist yet.
                    std::fs::create_dir_all(root).unwrap();
                    std::fs::write(
                        root.join("trim-3d-paint.txt"),
                        format!(
                            "Plane scale {:?} (x, y, z), viewport {:?}\n\
                             press at {from:?} (plane UV {:?})\n\
                             release at {to:?} (plane UV {:?})\n",
                            plane.scale, plane.rect, PLANE_STROKE[0], PLANE_STROKE[1]
                        ),
                    )
                    .unwrap();
                }
                EXPORT => {
                    c.action(UiAction::Request(CommandRequest::SetMode {
                        mode: ViewMode::TwoD,
                    }));
                    c.add_paint_layer();
                    c.inspectors.paint = PaintSettings {
                        color: PAINT_RGB.map(egui::ecolor::linear_f32_from_gamma_u8),
                        ..Default::default()
                    };
                    c.set_brush(Brush {
                        radius: 0.015,
                        hardness: 1.0,
                        opacity: 1.0,
                        mode: MaskMode::Replace,
                        dynamics: BrushDynamics::default(),
                    })
                    .unwrap();
                    let revision = c.session.document_revision();
                    c.paint_at(PAINT_UV, PaintPhase::Begin);
                    c.paint_at(PAINT_UV, PaintPhase::End);
                    assert!(
                        c.session.document_revision() > revision,
                        "paint stroke did not commit"
                    );
                    c.set_brush_enabled(false);
                    c.workspace.export_open = true;
                    c.workspace.mix.trim_export = true;
                }
                FLATTEN => {
                    c.workspace.export_open = false;
                    c.messages.toast = None;
                    assert_eq!(c.flatten_disabled(None), None);
                    c.request_flatten(None, "Workshop trims".into());
                }
                FLATTENED_EXPORT => {}
                _ => unreachable!(),
            }
            if matches!(self.stage, EXPORT | FLATTENED_EXPORT) {
                c.workspace.mix.trim_export = self.stage == EXPORT;
                c.export_options_mut().size = SizePolicy::Keep;
                c.export_options_mut().destination = destination.clone();
                c.export_options_mut().replace_existing = true;
                c.request_material_export().expect("capture trim export");
            }
            self.step.started = Some(Instant::now());
            ctx.request_repaint();
            return StepResult::Pending;
        }
        // The flat map uploads asynchronously. Let it present a new frame
        // after a map change before capturing, as in the other Studio scenarios.
        let visible = settled
            && self
                .step
                .started
                .is_some_and(|start| start.elapsed() >= Duration::from_secs(1));
        let ready = match self.stage {
            NEW_MIX => c.input.new_mix.is_some(),
            CREATE => settled,
            NORMAL_GUIDES | PLANE_NO_SHADOWS => visible,
            PLANE_GUIDES => {
                visible
                    && c.inspectors
                        .plane
                        .is_some_and(|plane| frame_uses_camera(c, &plane))
            }
            PLANE_PAINT => {
                let node = c.session.view_state().selected_layer;
                let uvs = node.map_or_else(Vec::new, |node| painted_uvs(c, node));
                let done = visible
                    && self.library_input.is_empty()
                    && c.session.history().active_stroke.is_none()
                    && uvs.len() >= 2;
                if done && !self.step.requested {
                    // The stroke starts and ends at the UVs under the pointer.
                    let (first, last) = (uvs[0], uvs[uvs.len() - 1]);
                    for (uv, expected) in [(first, PLANE_STROKE[0]), (last, PLANE_STROKE[1])] {
                        assert!(
                            (uv[0] - expected[0]).abs() < 4e-3
                                && (uv[1] - expected[1]).abs() < 4e-3,
                            "3D stroke at {uv:?}, clicked at {expected:?}"
                        );
                    }
                    let path = root.join("trim-3d-paint.txt");
                    let mut report = std::fs::read_to_string(&path).unwrap_or_default();
                    report.push_str(&format!(
                        "recorded {} samples: first UV {first:?}, last UV {last:?}\n",
                        uvs.len()
                    ));
                    std::fs::write(path, report).unwrap();
                }
                done
            }
            FLATTEN => {
                assert!(
                    c.messages.command.is_empty(),
                    "flatten failed: {}",
                    c.messages.command
                );
                let doc = c.session.layer_document().unwrap();
                visible
                    && doc.layers.layers.len() == 1
                    && doc.layers.layers[0]
                        .provenance()
                        .is_some_and(|p| p.flattened_from.is_some())
            }
            _ => c
                .export_status()
                .filter(|status| status.destination == destination)
                .is_some_and(|status| {
                    assert!(status.error.is_none(), "{:?}", status.error);
                    status.stage == texelith_gpu::ExportStage::Completed
                }),
        };
        if matches!(self.stage, EXPORT | FLATTENED_EXPORT) && ready && !self.step.requested {
            let files = inspect_export(&destination, extent, self.stage == EXPORT);
            let report = if self.stage == EXPORT {
                "exported-files.txt"
            } else {
                "flattened-files.txt"
            };
            std::fs::write(root.join(report), files).unwrap();
            c.messages.toast = None;
            if self.stage == FLATTENED_EXPORT {
                ctx.request_repaint();
                return StepResult::Advance;
            }
        }
        let name: [&str; STAGES] = [
            "new-mix-4x1",
            "trim-albedo-guides",
            "trim-normal-guides",
            "trim-3d-guides",
            "trim-3d-no-shadows",
            "trim-3d-paint",
            "trim-export",
            "trim-flattened",
            "trim-flattened-export",
        ];
        let name = name[self.stage];
        if self.capture_when(ctx, captures, name, ready) {
            self.last_capture_at = Some(Instant::now());
            ctx.request_repaint();
            StepResult::Advance
        } else {
            ctx.request_repaint_after(Duration::from_millis(30));
            StepResult::Pending
        }
    }
}
