//! Painting scenarios: brush, layer tools and weathering.
use super::*;

impl Driver {
    pub(super) fn painting(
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
                    crate::workspace::color_picker::open_armed_for_capture(ctx);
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

    pub(super) fn layer_tools(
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

    pub(super) fn weathering(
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
}
