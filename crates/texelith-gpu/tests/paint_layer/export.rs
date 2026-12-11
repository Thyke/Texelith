use super::{fixture::*, gpu::with_gpu};
use texelith_core::*;
use texelith_gpu::{ExportRequest, ExportStage, JobId};

#[test]
fn uv_texture_exports_every_source_albedo_texel_at_native_size() {
    with_gpu(|gpu| {
        let extent = Extent::new(37, 19).unwrap();
        let pixel = |i: usize| [i as u8, (i / 37 * 13) as u8, (i * 73) as u8, 255];
        let f = Fixture::with_color(gpu, extent, pixel);
        let rgba: Vec<_> = (0..(extent.width * extent.height) as usize)
            .flat_map(pixel)
            .collect();
        let descriptor =
            SourceDescriptor::from_rgba8(&rgba, extent, InputInterpretation::SrgbPhoto).unwrap();
        let mut doc =
            MaterialDocument::from_graph(&demo_material_from_source(descriptor).unwrap()).unwrap();
        doc.layers.intent = MaterialIntent::UvTexture;
        let graph = Graph::try_from(doc.compile().unwrap()).unwrap();
        let mut plan = BuiltinExportPresets
            .find("unreal-v1", 1)
            .unwrap()
            .bind(&graph, &[])
            .unwrap();
        plan.outputs.retain(|o| {
            o.channels.iter().all(
                |c| matches!(c.source, ChannelSource::Map(r, _) if r.port == OutputPort::Albedo),
            )
        });
        assert_eq!(plan.outputs.len(), 1);
        let snapshot = EvaluationSnapshot {
            generation: 1,
            graph,
        };
        let capture = ExportCapture::new(&snapshot, 1, &plan).unwrap();
        f.worker
            .request_export(ExportRequest::new(JobId(22), capture, plan).unwrap())
            .unwrap();
        let plane = wait(|| {
            if let Some(p) = f.worker.try_export_progress() {
                assert!(
                    !matches!(p.stage, ExportStage::Failed | ExportStage::Cancelled),
                    "{p:?}"
                );
            }
            f.worker.try_export_plane()
        });
        assert_eq!(plane.metadata.extent, extent);
        let expected: Vec<_> = rgba
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|&[r, g, b, _]| [r, g, b])
            .collect();
        assert_eq!(plane.pixels, expected);
        f.worker.acknowledge_export(plane, Ok(())).unwrap();
        f.worker.join().unwrap();
    });
}

#[test]
fn full_resolution_export_contains_composited_linear_albedo() {
    export_matches(LayerBlend::Normal);
}

#[test]
fn full_resolution_export_uses_the_layer_blend_mode() {
    export_matches(LayerBlend::Multiply);
}

fn export_matches(blend: LayerBlend) {
    with_gpu(|gpu| {
        let f = Fixture::new(gpu, Extent::new(37, 45).unwrap());
        let strokes = [color(1, [0.03, 0.5], [0.0, 1.0, 0.5])];
        let graph = f.layer_with_blend(&strokes, 0.5, true, blend);
        let albedo = graph.material_outputs().unwrap()[&MapKind::Albedo];
        let snapshot = EvaluationSnapshot {
            generation: 1,
            graph,
        };
        let plan = ExportPlan {
            source_extent: f.extent,
            size: SizePolicy::Keep,
            naming: "T_{name}_{map}".into(),
            profile: EngineProfile {
                id: "custom".into(),
                revision: 1,
                engine_safe_srgb: false,
                normal_convention: NormalConvention::OpenGl,
            },
            outputs: vec![ExportOutput {
                name: "albedo".into(),
                format: ExportFormat::Png8,
                channels: [Component::R, Component::G, Component::B]
                    .map(|c| ChannelSpec {
                        source: ChannelSource::Map(albedo, c),
                        invert: false,
                        transfer: Transfer::Linear,
                    })
                    .into(),
                normal_has_negative_z: false,
                quantization: None,
                import_hints: None,
            }],
            displacement: DisplacementSettings::default(),
            padding: Boundary::Repeat,
        };
        let capture = ExportCapture::new(&snapshot, 1, &plan).unwrap();
        f.worker
            .request_export(ExportRequest::new(JobId(202), capture, plan).unwrap())
            .unwrap();
        let plane = wait(|| {
            if let Some(p) = f.worker.try_export_progress() {
                assert!(
                    !matches!(p.stage, ExportStage::Failed | ExportStage::Cancelled),
                    "{p:?}"
                );
            }
            f.worker.try_export_plane()
        });
        assert_eq!(plane.metadata.extent, f.extent);
        let expected =
            reference_blend_over(f.extent, &strokes, 0.5, MapKind::Albedo, blend, |_| {
                [1.0, 0.0, 1.0, 1.0]
            });
        assert_eq!(plane.pixels.len(), expected.len() * 3);
        for (rgb, expected) in plane.pixels.as_chunks::<3>().0.iter().zip(expected) {
            for c in 0..3 {
                assert!(rgb[c].abs_diff((255.0 * expected[c]).round() as u8) <= 1);
            }
        }
        f.worker.acknowledge_export(plane, Ok(())).unwrap();
        f.worker.join().unwrap();
    });
}
