#[allow(dead_code)]
#[path = "support/abi.rs"]
mod abi;
#[allow(dead_code)]
#[path = "paint_layer/fixture.rs"]
mod fixture;
#[path = "mvp_t057/gpu.rs"]
mod gpu;
#[path = "common/gpu_availability.rs"]
mod gpu_availability;
#[allow(dead_code)]
#[path = "mvp_t056/reference.rs"]
mod mask_reference;

use fixture::{Fixture, wait};
use gpu::{Gpu, with_gpu};
use texelith_core::{
    ParameterId::{
        DecalHeight, DecalWidth, HeightBlend, Invert, MaskBreakup, MaskDetail, MaskHigh, MaskLow,
        MaskNoiseScale, MaskSeed,
    },
    ParameterValue::{Bool, Float, UInt},
    *,
};
use texelith_gpu::*;

const MAGENTA: [f64; 4] = [1.0, 0.0, 1.0, 1.0];
const GREEN: [f64; 4] = [0.0, 1.0, 0.0, 1.0];

fn height_field(gpu: &Gpu, width: u32, height: u32, field: impl Fn(f32) -> f32) -> Fixture {
    Fixture::with_height_field(
        gpu,
        Extent::new(width, height).unwrap(),
        |_| [255, 0, 255, 255],
        |i| field((i % width as usize) as f32 / (width - 1) as f32),
    )
}

fn layer(f: &Fixture, material: bool, alpha: u8) -> (Session, NodeId) {
    let pixels = TypedSourcePixels::Rgba8 {
        pixels: vec![0, 255, 0, alpha].into(),
        interpretation: InputInterpretation::SrgbPhoto,
    };
    let descriptor = pixels.descriptor(Extent::new(1, 1).unwrap()).unwrap();
    f.worker
        .install_typed_source(TypedSourceUpload {
            pixels,
            descriptor: descriptor.clone(),
        })
        .unwrap();
    assert!(matches!(
        wait(|| f.worker.try_event()),
        WorkerEvent::SourceReady { content_hash } if content_hash == descriptor.content_hash
    ));

    let mut session = Session::from_snapshot(EvaluationSnapshot {
        generation: 1,
        graph: f.base.clone(),
    });
    let token = ImportToken(1);
    let source = OpaqueLocator("installed green photo".into());
    if material {
        session
            .dispatch(CommandRequest::AddMaterialLayer { token, source })
            .unwrap();
        session
            .complete_layer_material_import(token, descriptor)
            .unwrap();
    } else {
        session
            .dispatch(CommandRequest::AddDecalLayer { token, source })
            .unwrap();
        session.complete_decal_import(token, descriptor).unwrap();
    }
    let node = session.view_state().selected_layer.unwrap();
    (session, node)
}

fn set(session: &mut Session, node: NodeId, parameter: ParameterId, value: ParameterValue) {
    session
        .dispatch(CommandRequest::SetParameter {
            address: ParameterAddress { node, parameter },
            value,
            gesture: None,
        })
        .unwrap();
}

fn attach_mask(session: &mut Session, node: NodeId, source: MaskSource) -> OutputRef {
    session.dispatch(CommandRequest::AddMask { node }).unwrap();
    session
        .dispatch(CommandRequest::SetMaskSource { node, source })
        .unwrap();
    session
        .snapshot()
        .unwrap()
        .graph
        .material_node(node)
        .unwrap()
        .inputs
        .iter()
        .find(|edge| edge.port == InputPort::Mask)
        .unwrap()
        .source
}

fn read(gpu: &Gpu, material: &CompletedMaterial, kind: MapKind) -> Vec<[f64; 4]> {
    let texture = material.outputs[&kind].texture();
    assert_eq!(
        (texture.width(), texture.height()),
        (material.extent.width, material.extent.height)
    );
    gpu.read(texture)
}

fn read_mask(
    gpu: &Gpu,
    f: &Fixture,
    session: &Session,
    mask: OutputRef,
    request_id: u64,
) -> Vec<f64> {
    let graph = session.snapshot().unwrap().graph;
    let mut request = f.request(&graph, &[], request_id, Quality::Full);
    request.outputs.insert(MapKind::Mask, mask);
    let material = f.evaluate(request);
    assert_eq!(
        material.outputs[&MapKind::Mask].texture().format(),
        wgpu::TextureFormat::R32Float
    );
    read(gpu, &material, MapKind::Mask)
        .into_iter()
        .map(|p| p[0])
        .collect()
}

fn smoothstep(low: f64, high: f64, value: f64) -> f64 {
    let t = ((value - low) / (high - low)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn near(actual: f64, expected: f64, tolerance: f64) {
    assert!(
        (actual - expected).abs() <= tolerance,
        "{actual} vs {expected}"
    );
}

#[test]
fn height_levels_invert_and_breakup() {
    with_gpu(|gpu| {
        let ramp = |x| 0.125 + 0.75 * x;
        let f = height_field(gpu, 128, 32, ramp);
        let (mut session, node) = layer(&f, false, 255);
        let mask = attach_mask(&mut session, node, MaskSource::Height);
        set(&mut session, mask.node, MaskLow, Float(0.25));
        set(&mut session, mask.node, MaskHigh, Float(0.75));
        let original = read_mask(gpu, &f, &session, mask, 1);
        for (i, &actual) in original.iter().enumerate() {
            near(
                actual,
                smoothstep(0.25, 0.75, f64::from(ramp((i % 128) as f32 / 127.0))),
                1e-6,
            );
        }

        set(&mut session, mask.node, Invert, Bool(true));
        let inverted = read_mask(gpu, &f, &session, mask, 2);
        for (&before, &after) in original.iter().zip(&inverted) {
            near(after, 1.0 - before, 1e-6);
        }
        set(&mut session, mask.node, MaskSeed, UInt(u32::MAX));
        assert_eq!(read_mask(gpu, &f, &session, mask, 3), inverted);

        set(&mut session, mask.node, MaskBreakup, Float(1.0));
        let eroded = read_mask(gpu, &f, &session, mask, 4);
        assert!(
            eroded
                .iter()
                .zip(&inverted)
                .all(|(&a, &b)| (0.0..=b).contains(&a))
        );
        assert!(eroded.iter().zip(&inverted).any(|(&a, &b)| b - a > 0.1));

        set(&mut session, mask.node, MaskBreakup, Float(0.0));
        assert_eq!(read_mask(gpu, &f, &session, mask, 5), inverted);
        f.worker.join().unwrap();
    });
}

#[test]
fn noise_is_periodic_and_resolution_independent() {
    with_gpu(|gpu| {
        let noise = |size| {
            let f = height_field(gpu, size, size, |_| 0.25);
            let (mut session, node) = layer(&f, false, 255);
            let mask = attach_mask(&mut session, node, MaskSource::Noise);
            set(&mut session, mask.node, MaskLow, Float(0.0));
            set(&mut session, mask.node, MaskHigh, Float(1.0));
            set(&mut session, mask.node, MaskNoiseScale, UInt(4));
            set(&mut session, mask.node, MaskSeed, UInt(u32::MAX));
            let values = read_mask(gpu, &f, &session, mask, 1);
            assert_eq!(values, read_mask(gpu, &f, &session, mask, 2));
            set(&mut session, mask.node, MaskSeed, UInt(1));
            assert_ne!(values, read_mask(gpu, &f, &session, mask, 3));
            f.worker.join().unwrap();
            values
        };
        let low = noise(128);
        let high = noise(256);
        for i in 0..128 {
            // Opposite edge pixels sample half a texel to either side of the seam.
            near(low[i * 128], low[i * 128 + 127], 0.007);
            near(low[i], low[127 * 128 + i], 0.007);
            for x in 0..128 {
                let j = 2 * i * 256 + 2 * x;
                let averaged = (high[j] + high[j + 1] + high[j + 256] + high[j + 257]) * 0.25;
                near(low[i * 128 + x], averaged, 0.006);
            }
        }
    });
}

#[test]
fn cavity_mask_limits_material_to_the_groove() {
    with_gpu(|gpu| {
        let f = height_field(gpu, 128, 64, |x| {
            let distance = ((x - 0.5).abs() * 12.0).min(1.0);
            0.1 + 0.8 * distance * distance
        });
        let (mut session, node) = layer(&f, true, 255);
        set(&mut session, node, HeightBlend, Bool(false));
        let unmasked = session.snapshot().unwrap().graph;
        let mask = attach_mask(&mut session, node, MaskSource::Cavities);
        set(&mut session, mask.node, MaskDetail, Float(1.0));
        let masked = session.snapshot().unwrap().graph;
        let mut request = f.request(&masked, &[MapKind::Albedo], 1, Quality::Full);
        request.outputs.insert(MapKind::Mask, mask);
        let rendered = f.evaluate(request);
        let values = read(gpu, &rendered, MapKind::Mask);
        let albedo = read(gpu, &rendered, MapKind::Albedo);
        let groove = 32 * 128 + 64;
        let flat = 32 * 128 + 16;
        assert!(
            values[groove][0] > 0.99,
            "groove mask: {:?}",
            values[groove]
        );
        assert_eq!(values[flat][0], 0.0);
        assert_eq!(albedo[groove], GREEN);
        assert_eq!(albedo[flat], MAGENTA);
        for (p, m) in albedo.iter().zip(values) {
            near(p[0], 1.0 - m[0], 0.001);
            near(p[1], m[0], 0.001);
        }

        let before = f.evaluate(f.request(&unmasked, &[MapKind::Albedo], 2, Quality::Full));
        assert!(
            read(gpu, &before, MapKind::Albedo)
                .iter()
                .all(|p| *p == GREEN)
        );
        f.worker.join().unwrap();
    });
}

#[test]
fn cavity_detail_separates_a_wide_groove_from_fine_height_noise() {
    with_gpu(|gpu| {
        let width = 1024;
        let f = height_field(gpu, width, 64, |x| {
            let distance = ((x - 0.5).abs() * 19.0).min(1.0);
            let noise = (x * 217.0 * std::f32::consts::TAU).sin() * 0.018;
            0.1 + 0.88 * distance * distance + noise
        });
        let (mut session, node) = layer(&f, true, 255);
        let mask = attach_mask(&mut session, node, MaskSource::Cavities);

        let row_center = (32 * width + width / 2) as usize;
        let mean = |samples: &[f64]| samples.iter().sum::<f64>() / samples.len() as f64;
        let coarse = read_mask(gpu, &f, &session, mask, 1);
        let coarse_flat = mean(&coarse[row_center - 400..row_center - 200]);
        let groove = mean(&coarse[row_center - 8..row_center + 8]);
        assert!(coarse_flat < 0.2, "coarse flat mean: {coarse_flat}");
        assert!(groove > 0.6, "coarse groove mean: {groove}");

        set(&mut session, mask.node, MaskDetail, Float(1.0));
        let fine = read_mask(gpu, &f, &session, mask, 2);
        let fine_flat = mean(&fine[row_center - 400..row_center - 200]);
        assert!(fine_flat > coarse_flat + 0.2, "fine flat mean: {fine_flat}");
        f.worker.join().unwrap();
    });
}

#[test]
fn height_mask_cuts_decal_in_full_proxy_and_export() {
    with_gpu(|gpu| {
        let f = height_field(gpu, 2048, 32, |x| x);
        let (mut session, node) = layer(&f, false, 128);
        set(&mut session, node, DecalWidth, Float(1.0));
        set(&mut session, node, DecalHeight, Float(1.0));
        let mask = attach_mask(&mut session, node, MaskSource::Height);
        let graph = session.snapshot().unwrap().graph;
        let mut full = Vec::new();
        for (id, quality) in [(1, Quality::Full), (2, Quality::Proxy)] {
            let mut request = f.request(&graph, &[MapKind::Albedo], id, quality);
            request.outputs.insert(MapKind::Mask, mask);
            let material = f.evaluate(request);
            let pixels = read(gpu, &material, MapKind::Albedo);
            let values = read(gpu, &material, MapKind::Mask);
            let width = material.extent.width as usize;
            let expected_width = if quality == Quality::Proxy {
                1024
            } else {
                2048
            };
            assert_eq!(width, expected_width);
            assert_eq!(pixels[0], MAGENTA);
            near(pixels[width - 1][1], 128.0 / 255.0, 0.001);
            for (pixel, value) in pixels.iter().zip(values) {
                let alpha = value[0] * 128.0 / 255.0;
                near(pixel[0], 1.0 - alpha, 0.001);
                near(pixel[1], alpha, 0.001);
                near(pixel[2], 1.0 - alpha, 0.001);
            }
            if quality == Quality::Full {
                full = pixels;
            }
        }

        f.clear();
        let albedo = graph.material_outputs().unwrap()[&MapKind::Albedo];
        let snapshot = EvaluationSnapshot {
            generation: 2,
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
            .request_export(ExportRequest::new(JobId(228), capture, plan).unwrap())
            .unwrap();
        let plane = wait(|| {
            if let Some(progress) = f.worker.try_export_progress() {
                assert!(
                    !matches!(progress.stage, ExportStage::Failed | ExportStage::Cancelled),
                    "{progress:?}"
                );
            }
            f.worker.try_export_plane()
        });
        assert_eq!(plane.metadata.extent, f.extent);
        let (pixels, remainder) = plane.pixels.as_chunks::<3>();
        assert!(remainder.is_empty());
        assert_eq!(pixels.len(), full.len());
        for (pixel, expected) in pixels.iter().zip(full) {
            for (&code, value) in pixel.iter().zip(expected) {
                assert!(code.abs_diff((value * 255.0).round() as u8) <= 1);
            }
        }
        f.worker.acknowledge_export(plane, Ok(())).unwrap();
        f.worker.join().unwrap();
    });
}
