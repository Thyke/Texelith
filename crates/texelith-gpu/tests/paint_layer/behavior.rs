use super::{fixture::*, gpu::with_gpu};
use texelith_core::*;
use texelith_gpu::{MaterialPlan, Quality, paint_layer::diagnostics};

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
