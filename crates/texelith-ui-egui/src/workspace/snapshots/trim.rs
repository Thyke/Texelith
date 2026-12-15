use super::*;
use std::path::Path;

const PAINT_UV: [f32; 2] = [0.83, 0.78];
const PAINT_RGB: [u8; 3] = [226, 165, 84];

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
        let destination = std::path::absolute(root.join(if self.stage == 5 {
            "flattened-export"
        } else {
            "export"
        }))
        .unwrap();
        if self.step.started.is_none() {
            match self.stage {
                0 => {
                    c.start_screen = false;
                    c.open_new_mix_dialog();
                    let draft = c.input.new_mix.as_mut().unwrap();
                    draft.name = "Workshop trims".into();
                    draft.aspect = 4;
                }
                1 => {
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
                2 => {
                    c.action(UiAction::Request(CommandRequest::SelectMap {
                        map: MapKind::Normal,
                    }));
                }
                3 => {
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
                4 => {
                    c.workspace.export_open = false;
                    c.messages.toast = None;
                    assert_eq!(c.flatten_disabled(None), None);
                    c.request_flatten(None, "Workshop trims".into());
                }
                5 => {}
                _ => unreachable!(),
            }
            if matches!(self.stage, 3 | 5) {
                c.workspace.mix.trim_export = self.stage == 3;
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
            0 => c.input.new_mix.is_some(),
            1 => settled,
            2 => visible,
            4 => {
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
        if matches!(self.stage, 3 | 5) && ready && !self.step.requested {
            let files = inspect_export(&destination, extent, self.stage == 3);
            let report = if self.stage == 3 {
                "exported-files.txt"
            } else {
                "flattened-files.txt"
            };
            std::fs::write(root.join(report), files).unwrap();
            c.messages.toast = None;
            if self.stage == 5 {
                ctx.request_repaint();
                return StepResult::Advance;
            }
        }
        let name = [
            "new-mix-4x1",
            "trim-albedo-guides",
            "trim-normal-guides",
            "trim-export",
            "trim-flattened",
            "trim-flattened-export",
        ][self.stage];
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
