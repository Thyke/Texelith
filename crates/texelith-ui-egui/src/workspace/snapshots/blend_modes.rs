//! The blend mode dropdown scenario.
use super::*;

impl Driver {
    /// B-2 evidence: a Worley grime layer over the base photo in Multiply,
    /// then Overlay, then its height in Normal and in Add mode with the channel
    /// rows open, then the Blend mode and Height channel dropdowns opened.
    pub(super) fn blend_modes(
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
                c.add_library_entry(crate::workspace::library::LibraryDrag::Noise, None);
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
}
