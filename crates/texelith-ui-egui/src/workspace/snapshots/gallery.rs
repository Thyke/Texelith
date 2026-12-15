//! The gallery scenario and its scene setup helpers.
use super::*;

impl Driver {
    /// The README Mix gallery at 1920×1080: the start screen, a Noise layer
    /// over the base photo in four blend modes, the gallery photo
    /// height-blended over the base with moss in the cavities, and the same
    /// stack painted on the Cube preview shape.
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
                    let moss =
                        crate::library::smart::builtin_index("moss-in-crevices").expect("built-in");
                    c.insert_builtin_smart(moss, Some(brick))
                        .expect("insert Moss in crevices");
                    c.workspace.library_open = Some(true);
                    c.workspace.library_filter = crate::workspace::library::LibraryFilter::All;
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
}

/// The layer's mask as three items: Cavities, Noise (Perlin) multiplied at 70%,
/// then Levels.
/// README Mix gallery stages. An empty name waits for the gallery photo layer.
pub(super) const GALLERY: [&str; 10] = [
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
