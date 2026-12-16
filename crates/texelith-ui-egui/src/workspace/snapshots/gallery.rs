//! The gallery scenario and its scene setup helpers.
use super::*;

impl Driver {
    /// The README Mix gallery at 1920×1080: the start screen, a Noise layer
    /// over the base photo in four blend modes, the gallery photo
    /// height-blended over the base with four generator presets, and the
    /// same stack painted on the Rounded cube preview shape.
    pub(super) fn gallery(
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
                    c.add_library_entry(crate::workspace::library::LibraryDrag::Noise, None);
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
                    self.gallery_generator(c, GeneratorPreset::MossInCrevices, "Moss in crevices");
                    c.workspace.library_open = Some(true);
                    c.workspace.library_filter = crate::workspace::library::LibraryFilter::All;
                    gallery_view(
                        c,
                        PreviewMesh::Plane,
                        Camera {
                            yaw: 0.33,
                            pitch: 0.63,
                            distance: 2.42,
                            target: [-0.08, -0.16, 0.0],
                        },
                    );
                    c.library.settings.viewport.exposure = 0.95;
                    c.action(UiAction::Request(CommandRequest::SelectLayer {
                        node: Some(brick),
                    }));
                }
                9 => {
                    let folder = config.ui_snapshot.as_ref().expect("gallery captures");
                    std::fs::create_dir_all(folder).expect("gallery capture directory");
                    let path = folder.join("rounded-cube.obj");
                    std::fs::write(&path, super::daily_loop::rounded_cube_obj())
                        .expect("gallery rounded cube");
                    // Attach to the existing mix so the model-based generators share its base.
                    let mesh = c.locator(path);
                    c.action(UiAction::Request(CommandRequest::NewModel {
                        mesh,
                        extent: Extent::square(2048),
                    }));
                    c.workspace.library_open = Some(false);
                }
                10..=13 => {
                    let (preset, label) = GALLERY_GENERATORS[self.stage - 10];
                    self.gallery_generator(c, preset, label);
                    let mesh = c.session.view_state().mesh.clone();
                    gallery_view(c, mesh, gallery_cube_camera(4.65));
                }
                14 => {
                    c.workspace.library_open = Some(false);
                    gallery_view(c, PreviewMesh::RoundedCube, gallery_cube_camera(2.85));
                    self.gallery_generator(c, GeneratorPreset::MossInCrevices, "Moss in crevices");
                    c.add_paint_layer();
                    let node = c.session.view_state().selected_layer.expect("Paint layer");
                    c.action(UiAction::Request(CommandRequest::RenameLayer {
                        node,
                        name: "Moss brush strokes".into(),
                    }));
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
            if self.stage == 9 {
                return if ready
                    && matches!(
                        c.workspace.mix.model.bake_status,
                        Some(texelith_gpu::mesh_maps::ModelBakeStatus::Ready { .. })
                    ) {
                    StepResult::Advance
                } else {
                    ctx.request_repaint_after(Duration::from_millis(33));
                    StepResult::Pending
                };
            }
            // Wait for the photo layer above the base.
            return if ready && layer_count == 2 && top.is_some() && c.selected_material_layer() {
                StepResult::Advance
            } else {
                StepResult::Pending
            };
        }
        c.messages.toast = None;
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
            c.create_new_mix("Rock and brick", texelith_core::Extent::square(2048));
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

    fn gallery_generator(&mut self, c: &mut Controls, preset: GeneratorPreset, label: &str) {
        if let Some(node) = self.daily_layer.take() {
            c.action(UiAction::Request(CommandRequest::RemoveLayer { node }));
        }
        let brick = c
            .session()
            .layer_document()
            .and_then(|document| {
                document
                    .layers
                    .layers
                    .iter()
                    .find(|layer| layer.name.as_deref() == Some(GALLERY_LAYER))
            })
            .expect("gallery brick layer")
            .id
            .node();
        c.action(UiAction::Request(CommandRequest::SelectLayer {
            node: Some(brick),
        }));
        c.arm_masked_add(preset);
        let mut values = super::daily_loop::generator_solid(preset);
        if preset == GeneratorPreset::MossInCrevices {
            values.albedo = [0.048, 0.081, 0.023];
        }
        c.action(UiAction::Request(CommandRequest::AddMaterialSolid {
            values,
        }));
        let node = c
            .session
            .view_state()
            .selected_layer
            .expect("generator layer");
        assert_ne!(node, brick, "generator layer was not added");
        c.action(UiAction::Request(CommandRequest::RenameLayer {
            node,
            name: label.into(),
        }));
        c.workspace.mix.open_masked = false;
        self.daily_layer = Some(node);
    }
}

/// README Mix gallery stages. An empty name waits for the gallery photo layer.
pub(super) const GALLERY: [&str; 15] = [
    "gallery-start",
    "",
    "blend-base",
    "blend-normal",
    "blend-multiply",
    "blend-overlay",
    "blend-height-add",
    "",
    "hero",
    "",
    "generator-edge-wear",
    "generator-moss",
    "generator-snow",
    "generator-leaks",
    "mix-model",
];

const GALLERY_GENERATORS: [(GeneratorPreset, &str); 4] = [
    (GeneratorPreset::EdgeWear, "Edge wear"),
    (GeneratorPreset::MossInCrevices, "Moss in crevices"),
    (GeneratorPreset::SnowOnTop, "Snow on top"),
    (GeneratorPreset::Leaks, "Leaks and streaks"),
];

/// The gallery photo layer's name in the hero.
const GALLERY_LAYER: &str = "Red brick";

/// A 3D view of `mesh` from `camera`, with displacement and no split.
pub(super) fn gallery_view(c: &mut Controls, mesh: PreviewMesh, camera: Camera) {
    c.preview.split_view = false;
    c.preview.revision += 1;
    // The default Studio lighting over a neutral gradient keeps the focus on the material.
    c.library.settings.viewport.background = texelith_gpu::pbr::Background::Gradient;
    c.library.settings.viewport.shadow_resolution = texelith_gpu::pbr::ShadowResolution::default();
    c.library.settings.viewport.exposure = 0.55;
    c.preview.environment_rotation = 0.0;
    for request in [
        CommandRequest::SelectMap {
            map: MapKind::Albedo,
        },
        CommandRequest::SetMode {
            mode: ViewMode::ThreeD,
        },
        CommandRequest::SetMesh { mesh },
        CommandRequest::SetCamera { camera },
        CommandRequest::SetLight {
            light: Light {
                direction: [-0.34, 0.44, 1.0],
                intensity: 2.65,
                ..Default::default()
            },
        },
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

fn gallery_cube_camera(distance: f32) -> Camera {
    Camera {
        yaw: 0.56,
        pitch: 0.39,
        distance,
        ..Default::default()
    }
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

pub(super) fn snapshot_mask_stack(c: &mut Controls, layer: NodeId) {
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

pub(super) fn paint_moss(c: &mut Controls) {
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
