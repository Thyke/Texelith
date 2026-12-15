//! Mix scenarios: model, base, start card, flatten and linked masks.
use super::*;

impl Driver {
    pub(super) fn model(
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
                    c.workspace.library_filter = crate::workspace::library::LibraryFilter::All;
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

    pub(super) fn mix_base(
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
    pub(super) fn mix_start(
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
                c.create_new_mix("Dune study", texelith_core::Extent::square(1024));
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

    pub(super) fn flatten(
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

    pub(super) fn linked_masks(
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
