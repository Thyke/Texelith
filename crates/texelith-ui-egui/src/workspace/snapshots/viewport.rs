//! Viewport and map scenarios: displacement, UV, atlas and surface controls.
use super::*;

impl Driver {
    pub(super) fn viewport(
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

    pub(super) fn displacement(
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

    pub(super) fn uv_texture(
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

    pub(super) fn atlas(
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
        let Some(crate::workspace::layers::MaterialLayer {
            source: crate::workspace::layers::MaterialPropertiesSource::Set(maps),
            ..
        }) = crate::workspace::layers::material_layer(&c.session, node)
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

    pub(super) fn surface_controls(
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

    pub(super) fn procedural_surface(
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
                crate::workspace::library::LibraryDrag::Liquid
            } else {
                crate::workspace::library::LibraryDrag::Noise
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
}
