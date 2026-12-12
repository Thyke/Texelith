use super::{fixture::*, gpu::with_gpu};
use texelith_core::*;
use texelith_gpu::{MaterialPlan, Quality, paint_layer::diagnostics};

#[test]
fn height_modes_accumulate_cancel_and_replay_at_1k_and_2k() {
    with_gpu(|gpu| {
        let extent = Extent::new(2048, 2048).unwrap();
        let f = Fixture::new(gpu, extent);
        let mut raise = color(1, [0.5; 2], [0.; 3]);
        raise.paint = PaintValues {
            height: Some(0.125),
            height_mode: HeightPaintMode::Raise,
            ..Default::default()
        };
        raise.stroke.points[0].pressure = 1.0;
        raise.stroke.brush.opacity = 0.5;
        raise.stroke.brush.hardness = 0.5;
        let mut raise_again = raise.clone();
        raise_again.stroke.id = StrokeId(2);
        let mut lower = raise_again.clone();
        lower.paint.height_mode = HeightPaintMode::Lower;
        let mut set = raise.clone();
        set.paint.height_mode = HeightPaintMode::Set;
        let proxy = texelith_gpu::proxy_extent(extent).unwrap();
        assert_eq!(proxy, Extent::new(1024, 1024).unwrap());
        for (i, (strokes, expected)) in [
            (vec![raise.clone()], 0.3125),
            (vec![raise.clone(), raise_again], 0.375),
            (vec![raise, lower], 0.25),
            (vec![set], 0.1875),
        ]
        .into_iter()
        .enumerate()
        {
            let graph = f.layer(&strokes, 1.0, true);
            let id = 1 + i as u64 * 2;
            let sample = |quality, id, size: Extent| {
                let material = f.evaluate(f.request(&graph, &[MapKind::Height], id, quality));
                let pixels = gpu.read(material.outputs[&MapKind::Height].texture());
                let at = |u: f32, v: f32| {
                    pixels[((v * size.height as f32) as u32 * size.width
                        + (u * size.width as f32) as u32) as usize][0]
                };
                [at(0.5, 0.5), at(0.64, 0.5), at(0.75, 0.5)]
            };
            let full = sample(Quality::Full, id, extent);
            let small = sample(Quality::Proxy, id + 1, proxy);
            assert_eq!(full[0], expected);
            assert_eq!(full[2], 0.25);
            for (a, b) in full.into_iter().zip(small) {
                assert!((a - b).abs() < 0.001, "{a} vs {b}");
            }
        }
        f.worker.join().unwrap();
    });
}

#[test]
fn dab_flow_builds_under_the_per_stroke_opacity_cap() {
    with_gpu(|gpu| {
        let extent = Extent::new(32, 32).unwrap();
        let f = Fixture::new(gpu, extent);
        let mut stroke = color(1, [0.5; 2], [0.; 3]);
        stroke.paint = PaintValues {
            height: Some(0.5),
            ..Default::default()
        };
        stroke.stroke.points[0].pressure = 1.0;
        stroke.stroke.brush.opacity = 0.5;
        stroke.stroke.brush.dynamics.flow = 0.5;
        let mut id = 0;
        for (count, value) in [(1, 0.3125), (2, 0.34375), (16, 0.375)] {
            id += 1;
            stroke.stroke.points.resize(count, stroke.stroke.points[0]);
            let graph = f.layer(std::slice::from_ref(&stroke), 1.0, true);
            let result = f.evaluate(f.request(&graph, &[MapKind::Height], id, Quality::Full));
            let pixels = gpu.read(result.outputs[&MapKind::Height].texture());
            assert!((pixels[16 * 32 + 16][0] - value).abs() < 0.0001);
        }
        f.worker.join().unwrap();
    });
}

fn clone_stamp(id: u64, mode: CloneMode) -> PaintStroke {
    let mut stamp = color(id, [0.1, 0.5], [0.; 3]);
    stamp.paint = PaintValues::default();
    stamp.clone = Some(CloneSource {
        offset: [-24. / 63., 0.],
        mode,
    });
    stamp.stroke.brush.mode = MaskMode::Replace;
    stamp.stroke.brush.opacity = 1.;
    stamp.stroke.brush.radius = 0.16;
    stamp.stroke.points[0].pressure = 1.;
    stamp
}

#[test]
fn clone_and_heal_sample_wrapped_material_inputs_on_an_odd_grid() {
    with_gpu(|gpu| {
        let extent = Extent::new(63, 39).unwrap();
        let f = Fixture::with_height_field(
            gpu,
            extent,
            |i| {
                let x = i % 63;
                let v = if x < 30 {
                    110
                } else {
                    165 + 20 * (x % 2) as u8
                };
                [v, 200 - v / 2, v / 2, 255]
            },
            |i| {
                let x = i % 63;
                if x < 30 {
                    -0.12567
                } else {
                    1.23456 + (x % 2) as f32 * 0.25
                }
            },
        );
        let kinds = [MapKind::Albedo, MapKind::Height];
        let base = f.evaluate(f.request(&f.base, &kinds, 1, Quality::Full));
        for (id, mode) in [(2, CloneMode::Clone), (3, CloneMode::Heal)] {
            let stroke = clone_stamp(id, mode);
            let coverage = crate::mask_reference::raster(
                extent,
                std::slice::from_ref(&stroke.stroke),
                Boundary::Repeat,
            );
            let graph = f.layer(&[stroke], 1., true);
            let result = f.evaluate(f.request(&graph, &kinds, id, Quality::Full));
            for map in kinds {
                let input = gpu.read(base.outputs[&map].texture());
                let actual = gpu.read(result.outputs[&map].texture());
                let at = |x: i32, y: i32, c: usize| {
                    input[(y.rem_euclid(39) * 63 + x.rem_euclid(63)) as usize][c]
                };
                // Independent 2D Gaussian convolution, support round(63 * 0.16 / 2).
                let low = |x, y, c| {
                    let mut sum = 0.;
                    let mut weights = 0.;
                    for j in -5..=5 {
                        for i in -5..=5 {
                            let w =
                                (-f64::from(i * i + j * j) / (2. * (5.0_f64 / 3.).powi(2))).exp();
                            sum += w * at(x + i, y + j, c);
                            weights += w;
                        }
                    }
                    sum / weights
                };
                for (i, &alpha) in coverage.iter().enumerate() {
                    let (x, y) = ((i % 63) as i32, (i / 63) as i32);
                    for c in 0..if map == MapKind::Height { 1 } else { 3 } {
                        let mut expected = input[i][c];
                        if alpha > 0.0 {
                            expected = at(x - 24, y, c);
                            if mode == CloneMode::Heal {
                                expected += low(x, y, c) - low(x - 24, y, c);
                            }
                            if map != MapKind::Height {
                                expected = expected.clamp(0., 1.);
                            }
                        }
                        let tolerance = if map == MapKind::Height {
                            0.00001
                        } else {
                            0.001
                        };
                        assert!(
                            (actual[i][c] - expected).abs() < tolerance,
                            "{mode:?} {map:?} ({x},{y}) channel {c}: {} vs {expected}",
                            actual[i][c]
                        );
                    }
                }
            }
        }
        f.worker.join().unwrap();
    });
}

#[test]
fn clone_checkpoints_track_channel_inputs_and_reuse_the_drag_prefix() {
    with_gpu(|gpu| {
        let mut f = Fixture::new(gpu, Extent::new(63, 39).unwrap());
        let mut lower = color(1, [0.72, 0.5], [0.; 3]);
        lower.paint.height = Some(0.9);
        f.base = f.layer(&[lower], 1., true);
        let lower_id = layer_stack(&f.base)[0];
        let render = |graph: &Graph, id| {
            let bundle = f.evaluate(f.request(graph, &[MapKind::Height], id, Quality::Full));
            gpu.read(bundle.outputs[&MapKind::Height].texture())
        };
        let mut strokes = [
            clone_stamp(1, CloneMode::Clone),
            clone_stamp(2, CloneMode::Heal),
        ];
        render(&f.layer(&strokes, 1., true), 1);
        let before = diagnostics();
        strokes[1].stroke.points.push(BrushSample {
            uv: [0.105, 0.51],
            pressure: 1.,
        });
        let graph = f.layer(&strokes, 1., true);
        let original = render(&graph, 2);
        assert_eq!(diagnostics(), (before.0 + 1, before.1 + 1));
        let mut s = Session::from_snapshot(EvaluationSnapshot {
            generation: 1,
            graph,
        });
        s.dispatch(CommandRequest::SetParameter {
            address: ParameterAddress {
                node: lower_id,
                parameter: ParameterId::LayerOpacity,
            },
            value: ParameterValue::Float(0.25),
            gesture: None,
        })
        .unwrap();
        let changed = s.snapshot().unwrap().graph;
        let count = diagnostics().1;
        let warm = render(&changed, 3);
        assert_eq!(
            diagnostics().1,
            count + 2,
            "both clone strokes must resample the changed input"
        );
        assert_ne!(warm, original);
        f.clear();
        assert_eq!(warm, render(&changed, 4));
        f.worker.join().unwrap();
    });
}

#[test]
fn four_k_full_resolution_color_replay_fits_one_gib() {
    let extent = Extent::new(4096, 4096).unwrap();
    let source = SourceDescriptor {
        extent,
        content_hash: [202; 32],
        interpretation: InputInterpretation::SrgbPhoto,
    };
    let base = configure_material(&material_from_source(source).unwrap(), false, false).unwrap();
    let mut session = Session::from_snapshot(EvaluationSnapshot {
        generation: 1,
        graph: base,
    });
    session.dispatch(CommandRequest::AddPaintLayer {}).unwrap();
    let mut dto = MaterialGraphDto::from(session.snapshot().unwrap().graph);
    let top = dto.outputs[&MapKind::Albedo];
    let layer = dto.graph.iter_mut().find(|n| n.id == top.node).unwrap();
    let MaterialNodeParams::PaintLayer {
        strokes,
        stroke_digest,
        ..
    } = &mut layer.params
    else {
        panic!("expected a paint layer");
    };
    strokes.extend([color(1, [0.2; 2], [0.5; 3]), color(2, [0.5; 2], [0.2; 3])]);
    *stroke_digest = paint_stroke_digest(strokes).unwrap();
    let request = texelith_gpu::MaterialRequest {
        job_id: texelith_gpu::JobId(202),
        request_id: 1,
        extent,
        quality: Quality::Full,
        outputs: [(MapKind::Albedo, top)].into(),
        snapshot: std::sync::Arc::new(EvaluationSnapshot {
            generation: 1,
            graph: Graph::try_from(dto).unwrap(),
        }),
    };
    let peak = MaterialPlan::new(&request, 1 << 30, Default::default())
        .unwrap()
        .peak_bytes();
    assert!(peak >= 4096 * 4096 * (8 + 8 + 8));
    assert!(MaterialPlan::new(&request, peak - 1, Default::default()).is_err());
}

#[test]
fn normal_blend_order_opacity_and_drag_match_reference_and_cold_replay() {
    with_gpu(|gpu| {
        let fixture = Fixture::new(gpu, Extent::new(67, 39).unwrap());
        let render = |strokes: &[PaintStroke], opacity, id| {
            let graph = fixture.layer(strokes, opacity, true);
            let bundle =
                fixture.evaluate(fixture.request(&graph, &[MapKind::Albedo], id, Quality::Full));
            gpu.read(bundle.outputs[&MapKind::Albedo].texture())
        };
        let first = color(1, [0.98, 0.5], [0.0, 1.0, 0.0]);
        let second = color(2, [0.04, 0.52], [0.125, 0.25, 0.875]);
        let mut strokes = [first.clone(), second.clone()];
        compare(
            &render(&strokes[..1], 1.0, 1),
            &reference(fixture.extent, &strokes[..1], 1.0),
        );
        let before = diagnostics();
        let ordered = render(&strokes, 1.0, 2);
        assert_eq!(
            diagnostics(),
            (before.0 + 1, before.1 + 1),
            "promote the last completed stroke"
        );
        compare(&ordered, &reference(fixture.extent, &strokes, 1.0));
        let count = diagnostics().1;
        compare(
            &render(&strokes, 0.5, 3),
            &reference(fixture.extent, &strokes, 0.5),
        );
        assert_eq!(
            diagnostics().1,
            count,
            "opacity reuses the complete accumulation"
        );

        let before = diagnostics();
        // Cross a segment batch boundary, then extend the existing last stroke.
        strokes[1]
            .stroke
            .points
            .extend((1..=260).map(|i| BrushSample {
                uv: [0.04 + i as f32 * 0.001, 0.52],
                pressure: 0.8,
            }));
        let dragged = render(&strokes, 0.5, 4);
        assert_eq!(diagnostics(), (before.0 + 1, before.1 + 1));
        fixture.clear();
        assert_eq!(dragged, render(&strokes, 0.5, 5));
        let reverse = [second, first];
        let reversed = render(&reverse, 1.0, 6);
        compare(&reversed, &reference(fixture.extent, &reverse, 1.0));
        assert_ne!(ordered, reversed);
        fixture.worker.join().unwrap();
    });
}

#[test]
fn albedo_modes_match_reference_and_reuse_accumulated_strokes() {
    with_gpu(|gpu| {
        let f = Fixture::with_color(gpu, Extent::new(47, 39).unwrap(), |_| [80, 190, 220, 255]);
        let render = |graph: &Graph, id| {
            let result = f.evaluate(f.request(graph, &[MapKind::Albedo], id, Quality::Full));
            gpu.read(result.outputs[&MapKind::Albedo].texture())
        };
        let base = render(&f.base, 1);
        let strokes = [
            color(1, [0.43, 0.47], [0.22, 0.55, 0.9375]),
            color(2, [0.56, 0.53], [0.62, 0.125, 0.75]),
        ];
        let opacity = 0.65;
        let graph = |blend| f.layer_with_blend(&strokes, opacity, true, blend);
        let normal = render(&graph(LayerBlend::Normal), 2);
        let counters = diagnostics();
        for (i, mode) in [
            LayerBlend::Normal,
            LayerBlend::Screen,
            LayerBlend::Overlay,
            LayerBlend::Add,
            LayerBlend::Multiply,
        ]
        .into_iter()
        .enumerate()
        {
            let actual = render(&graph(mode), i as u64 + 3);
            compare(
                &actual,
                &reference_blend_over(f.extent, &strokes, opacity, MapKind::Albedo, mode, |i| {
                    base[i]
                }),
            );
            assert_eq!(diagnostics(), counters, "{mode:?} reuses the accumulation");
        }
        assert_eq!(render(&graph(LayerBlend::Normal), 8), normal);
        assert_eq!(diagnostics(), counters);

        let white = [color(1, [0.5; 2], [1.0; 3])];
        assert_eq!(
            render(
                &f.layer_with_blend(&white, opacity, true, LayerBlend::Multiply),
                9
            ),
            base
        );
        f.clear();
        assert_eq!(render(&graph(LayerBlend::Normal), 10), normal);
        f.worker.join().unwrap();
    });
}

#[test]
fn add_keeps_height_above_one_and_updates_derived_normals() {
    with_gpu(|gpu| {
        let f = Fixture::with_sources(
            gpu,
            Extent::new(47, 39).unwrap(),
            |_| [255, 0, 255, 255],
            0.8,
        );
        let mut stroke = color(1, [0.5; 2], [0.5; 3]);
        stroke.stroke.brush.opacity = 1.0;
        stroke.stroke.points[0].pressure = 1.0;
        stroke.paint = PaintValues {
            height: Some(0.5),
            roughness: Some(1.0),
            metallic: Some(1.0),
            ..Default::default()
        };
        let strokes = [stroke];
        let kinds = [
            MapKind::Height,
            MapKind::Normal,
            MapKind::Roughness,
            MapKind::Metallic,
        ];
        let render = |mode, id| {
            let graph = f.layer_with_blend(&strokes, 1.0, true, mode);
            f.evaluate(f.request(&graph, &kinds, id, Quality::Full))
        };
        let normal = render(LayerBlend::Normal, 1);
        let counters = diagnostics();
        let add = render(LayerBlend::Add, 2);
        assert_eq!(diagnostics(), counters);
        let center = ((f.extent.height / 2) * f.extent.width + f.extent.width / 2) as usize;
        for (kind, expected) in [
            (MapKind::Height, 1.3),
            (MapKind::Roughness, 1.0),
            (MapKind::Metallic, 1.0),
        ] {
            let pixels = gpu.read(add.outputs[&kind].texture());
            assert!((pixels[center][0] - expected).abs() < 0.001, "{kind:?}");
        }
        assert_ne!(
            gpu.read(add.outputs[&MapKind::Normal].texture()),
            gpu.read(normal.outputs[&MapKind::Normal].texture()),
        );
        f.worker.join().unwrap();
    });
}

#[test]
fn erase_restores_both_channels_and_reuses_the_checkpoint_during_drag() {
    with_gpu(|gpu| {
        let f = Fixture::new(gpu, Extent::new(67, 39).unwrap());
        let kinds = [MapKind::Albedo, MapKind::Roughness];
        let render = |graph: &Graph, id| {
            let result = f.evaluate(f.request(graph, &kinds, id, Quality::Full));
            kinds.map(|kind| gpu.read(result.outputs[&kind].texture()))
        };
        let base = render(&f.base, 1);
        let mut paint = color(1, [0.5; 2], [0.0, 1.0, 0.0]);
        paint.paint.roughness = Some(0.125);
        let painted = render(&f.layer(std::slice::from_ref(&paint), 1.0, true), 2);

        let mut erase = paint.clone();
        erase.stroke.id = StrokeId(2);
        erase.stroke.points[0].pressure = 1.0;
        erase.stroke.brush.opacity = 0.5;
        erase.paint = PaintValues::default();
        erase.erase = true;
        let mut strokes = [paint, erase.clone()];
        let center = (f.extent.height / 2 * f.extent.width + f.extent.width / 2) as usize;
        let partial = render(&f.layer(&strokes, 1.0, true), 3);
        for (i, kind) in kinds.into_iter().enumerate() {
            assert_ne!(base[i][center], painted[i][center]);
            let half = std::array::from_fn(|c| (painted[i][center][c] + base[i][center][c]) * 0.5);
            compare(&partial[i][center..=center], &[half]);
            compare(
                &partial[i],
                &reference_over(f.extent, &strokes, 1.0, kind, |pixel| base[i][pixel]),
            );
        }

        let before = diagnostics();
        strokes[1].stroke.points.push(BrushSample {
            uv: [0.53, 0.5],
            pressure: 1.0,
        });
        let drag_graph = f.layer(&strokes, 1.0, true);
        let dragged = render(&drag_graph, 4);
        assert_eq!(diagnostics(), (before.0 + 2, before.1 + 2));
        f.clear();
        assert_eq!(dragged, render(&drag_graph, 5));

        erase.stroke.brush.opacity = 1.0;
        strokes[1] = erase;
        let full = render(&f.layer(&strokes, 1.0, true), 6);
        for (i, kind) in kinds.into_iter().enumerate() {
            compare(&full[i], &base[i]);
            compare(
                &full[i],
                &reference_over(f.extent, &strokes, 1.0, kind, |pixel| base[i][pixel]),
            );
        }
        f.worker.join().unwrap();
    });
}

#[test]
fn aliases_preserve_height_texture_and_normal_key_and_height_paint_changes_normals() {
    with_gpu(|gpu| {
        let f = Fixture::new(gpu, Extent::new(64, 64).unwrap());
        let kinds = [MapKind::Height, MapKind::Normal];
        let request = |graph: &Graph, id| f.request(graph, &kinds, id, Quality::Full);
        let keys = |request: &texelith_gpu::MaterialRequest| {
            MaterialPlan::new(request, 1 << 30, Default::default())
                .unwrap()
                .output_keys()
                .clone()
        };
        let base_request = request(&f.base, 1);
        let base_keys = keys(&base_request);
        let base = f.evaluate(base_request);
        let height = base.outputs[&MapKind::Height].texture();
        let normal = gpu.read(base.outputs[&MapKind::Normal].texture());
        let color = color(1, [0.45; 2], [0.5; 3]);
        let mut relief = color.clone();
        relief.paint.height = Some(0.875);
        for (i, (s, opacity, visible)) in [
            (&color, 1.0, true),
            (&relief, 1.0, false),
            (&relief, 0.0, true),
        ]
        .into_iter()
        .enumerate()
        {
            f.clear(); // Force the alias through evaluate instead of a material cache hit.
            let graph = f.layer(std::slice::from_ref(s), opacity, visible);
            let r = request(&graph, i as u64 + 2);
            assert_eq!(keys(&r), base_keys);
            let result = f.evaluate(r);
            assert_eq!(result.outputs[&MapKind::Height].texture(), height);
            assert_eq!(gpu.read(result.outputs[&MapKind::Normal].texture()), normal);
        }
        let painted = f.layer(&[relief], 1.0, true);
        let r = request(&painted, 5);
        assert_ne!(keys(&r)[&MapKind::Normal], base_keys[&MapKind::Normal]);
        let result = f.evaluate(r);
        let pixels = gpu.read(result.outputs[&MapKind::Height].texture());
        let center = pixels[28 * 64 + 28][0];
        assert!((center - (0.25 + (0.875 - 0.25) * 0.75 * 0.875)).abs() < 0.001);
        assert_ne!(gpu.read(result.outputs[&MapKind::Normal].texture()), normal);
        f.worker.join().unwrap();
    });
}

#[test]
fn proxy_and_full_rasterize_at_requested_extent_and_all_scalar_channels_composite() {
    with_gpu(|gpu| {
        let f = Fixture::with_color(gpu, Extent::new(1031, 17).unwrap(), |i| {
            [((i % 1031) % 256) as u8, ((i / 1031) * 13) as u8, 128, 255]
        });
        let mut stroke = color(1, [0.5; 2], [0.25; 3]);
        stroke.paint.roughness = Some(0.75);
        stroke.paint.metallic = Some(0.125);
        let strokes = [stroke];
        let painted = f.layer(&strokes, 1.0, true);
        let kinds = [MapKind::Albedo, MapKind::Roughness, MapKind::Metallic];
        for (i, quality) in [Quality::Proxy, Quality::Full].into_iter().enumerate() {
            let id = 2 * i as u64 + 1;
            let base = f.evaluate(f.request(&f.base, &kinds, id, quality));
            let result = f.evaluate(f.request(&painted, &kinds, id + 1, quality));
            let e = result.extent;
            let texture = result.outputs[&MapKind::Albedo].texture();
            assert_eq!((texture.width(), texture.height()), (e.width, e.height));
            let base_rgb = gpu.read(base.outputs[&MapKind::Albedo].texture());
            compare(
                &gpu.read(texture),
                &reference_over(e, &strokes, 1.0, MapKind::Albedo, |i| base_rgb[i]),
            );
            let center = ((e.height / 2) * e.width + e.width / 2) as usize;
            for (kind, v) in [(MapKind::Roughness, 0.75), (MapKind::Metallic, 0.125)] {
                let before = gpu.read(base.outputs[&kind].texture());
                let after = gpu.read(result.outputs[&kind].texture());
                assert_eq!(before[0], after[0]);
                let expected = before[center][0] * (1.0 - 0.75 * 0.875) + v * 0.75 * 0.875;
                assert!((after[center][0] - expected).abs() < 0.001);
            }
        }
        f.worker.join().unwrap();
    });
}
